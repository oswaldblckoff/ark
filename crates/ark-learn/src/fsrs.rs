use serde::{Deserialize, Serialize};

/// Target recall probability (90%) used by FSRS interval calculation.
pub const DEFAULT_TARGET_RETENTION: f64 = 0.90;
const SECS_PER_DAY: f64 = 86_400.0;
const FSRS_DECAY: f64 = -0.5;
const FSRS_FACTOR: f64 = 19.0 / 81.0;

/// Calibrated FSRS-4.5 default parameter weights `w[0..17]`.
const W: [f64; 17] = [
    0.4872, 1.4003, 3.7145, 13.8206, 5.1618, 1.2298, 0.8975, 0.031, 1.6474, 0.1367, 1.0461, 2.1072,
    0.0793, 0.3246, 1.587, 0.2272, 2.8755,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewRating {
    Again,
    Hard,
    Good,
    Easy,
}

impl ReviewRating {
    pub fn grade_num(self) -> f64 {
        match self {
            Self::Again => 1.0,
            Self::Hard => 2.0,
            Self::Good => 3.0,
            Self::Easy => 4.0,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Again => 0,
            Self::Hard => 1,
            Self::Good => 2,
            Self::Easy => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardMemoryState {
    pub stability_days: f64,
    pub difficulty: f64,
    pub reps: u32,
    pub lapses: u32,
    pub last_review_unix: Option<u64>,
    pub due_unix: u64,
}

impl CardMemoryState {
    pub fn new_unseen(now_unix: u64) -> Self {
        Self {
            stability_days: 0.0,
            difficulty: 0.0,
            reps: 0,
            lapses: 0,
            last_review_unix: None,
            due_unix: now_unix,
        }
    }
}

/// Power-law forgetting curve $R(t, S) = (1 + \frac{19}{81} \cdot \frac{t}{S})^{-0.5}$.
pub fn retrievability(elapsed_days: f64, stability_days: f64) -> f64 {
    if stability_days <= 0.0 {
        return 0.0;
    }
    let t = elapsed_days.max(0.0);
    (1.0 + FSRS_FACTOR * (t / stability_days)).powf(FSRS_DECAY)
}

fn next_interval_days(stability_days: f64, target_retention: f64) -> f64 {
    let r = target_retention.clamp(0.70, 0.99);
    let raw = (stability_days / FSRS_FACTOR) * (r.powf(1.0 / FSRS_DECAY) - 1.0);
    raw.clamp(0.01, 36_500.0)
}

fn clamp_difficulty(d: f64) -> f64 {
    d.clamp(1.0, 10.0)
}

fn initial_difficulty(rating: ReviewRating) -> f64 {
    clamp_difficulty(W[4] - W[5] * (rating.grade_num() - 3.0))
}

/// Computes the next FSRS memory state and due timestamp after a user review rating.
pub fn schedule_fsrs_review(
    prev: &CardMemoryState,
    rating: ReviewRating,
    now_unix: u64,
) -> CardMemoryState {
    if prev.reps == 0 || prev.stability_days <= 0.0 {
        let stability_days = W[rating.index()].max(0.1);
        let difficulty = initial_difficulty(rating);
        let interval_secs = if rating == ReviewRating::Again {
            600u64 // 10 minutes short re-learning step for brand-new missed card
        } else {
            (next_interval_days(stability_days, DEFAULT_TARGET_RETENTION)
                .round()
                .max(1.0)
                * SECS_PER_DAY) as u64
        };
        return CardMemoryState {
            stability_days,
            difficulty,
            reps: 1,
            lapses: u32::from(rating == ReviewRating::Again),
            last_review_unix: Some(now_unix),
            due_unix: now_unix.saturating_add(interval_secs),
        };
    }

    let elapsed_days = prev
        .last_review_unix
        .map(|last| (now_unix.saturating_sub(last) as f64) / SECS_PER_DAY)
        .unwrap_or(1.0)
        .max(0.01);

    let r = retrievability(elapsed_days, prev.stability_days);

    // Difficulty update with mean reversion toward D_0(Good)
    let d0_good = initial_difficulty(ReviewRating::Good);
    let next_d_raw = prev.difficulty - W[6] * (rating.grade_num() - 3.0);
    let difficulty = clamp_difficulty(W[7] * d0_good + (1.0 - W[7]) * next_d_raw);

    let (stability_days, lapses, interval_secs) = if rating == ReviewRating::Again {
        let post_lapse_s = (W[11]
            * difficulty.powf(-W[12])
            * ((prev.stability_days + 1.0).powf(W[13]) - 1.0)
            * (W[14] * (1.0 - r)).exp())
        .clamp(0.1, prev.stability_days.max(0.2));
        (
            post_lapse_s,
            prev.lapses.saturating_add(1),
            900u64, // 15-minute re-learning step after lapse
        )
    } else {
        let hard_penalty = if rating == ReviewRating::Hard {
            W[15]
        } else {
            1.0
        };
        let easy_bonus = if rating == ReviewRating::Easy {
            W[16]
        } else {
            1.0
        };
        let recall_growth = 1.0
            + W[8].exp()
                * (11.0 - difficulty)
                * prev.stability_days.powf(-W[9])
                * ((W[10] * (1.0 - r)).exp() - 1.0)
                * hard_penalty
                * easy_bonus;
        let next_s = (prev.stability_days * recall_growth).clamp(0.2, 36_500.0);
        let days = next_interval_days(next_s, DEFAULT_TARGET_RETENTION)
            .round()
            .max(1.0);
        (next_s, prev.lapses, (days * SECS_PER_DAY) as u64)
    };

    CardMemoryState {
        stability_days,
        difficulty,
        reps: prev.reps.saturating_add(1),
        lapses,
        last_review_unix: Some(now_unix),
        due_unix: now_unix.saturating_add(interval_secs),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fsrs_intervals_grow_monotonically_with_successful_recalls_and_shrink_on_lapse() {
        let t0 = 1_700_000_000u64;
        let c0 = CardMemoryState::new_unseen(t0);

        let c1 = schedule_fsrs_review(&c0, ReviewRating::Good, t0);
        assert_eq!(c1.reps, 1);
        assert!(c1.stability_days > 3.0);
        assert!(c1.due_unix > t0 + 86_400);

        let c2 = schedule_fsrs_review(&c1, ReviewRating::Good, c1.due_unix);
        assert!(c2.stability_days > c1.stability_days);
        assert!(c2.due_unix - c1.due_unix > c1.due_unix - t0);

        let lapsed = schedule_fsrs_review(&c2, ReviewRating::Again, c2.due_unix);
        assert_eq!(lapsed.lapses, 1);
        assert!(lapsed.stability_days < c2.stability_days);
    }
}

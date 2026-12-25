<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { FlashcardRecord, MotionTier } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { motionTier, onRefreshEngine }: Props = $props();

  let subTab = $state<"review" | "manage" | "courses">("review");
  let dueCards = $state<FlashcardRecord[]>([]);
  let allCards = $state<FlashcardRecord[]>([]);
  let stats = $state<{ total_cards: number; due_cards: number; mastered_cards: number }>({
    total_cards: 0,
    due_cards: 0,
    mastered_cards: 0,
  });
  let revealed = $state(false);

  let deckName = $state("Core Knowledge");
  let frontPrompt = $state("");
  let backAnswer = $state("");

  let courses = $state<{ course_id: string; title: string; completed_lessons: number; total_lessons: number; completion_percent: number }[]>([]);
  let courseJson = $state("");
  let msg = $state<string | null>(null);

  async function refreshLearn() {
    try {
      dueCards = await invoke<FlashcardRecord[]>("get_due_flashcards", { limit: 30 });
      allCards = await invoke<FlashcardRecord[]>("list_all_flashcards_cmd", { limit: 100 });
      stats = await invoke("get_learn_stats");
      courses = await invoke("list_course_progress");
      revealed = false;
    } catch (err) {
      msg = String(err);
    }
  }

  async function rateActive(rating: "again" | "hard" | "good" | "easy") {
    const active = dueCards[0];
    if (!active) return;
    try {
      await invoke("review_flashcard", { cardId: active.card_id, rating });
      await refreshLearn();
      await onRefreshEngine();
    } catch (err) {
      msg = String(err);
    }
  }

  async function addCard() {
    if (!frontPrompt.trim() || !backAnswer.trim()) return;
    try {
      await invoke("create_flashcard", {
        deckName: deckName.trim() || "General",
        frontPrompt: frontPrompt.trim(),
        backAnswer: backAnswer.trim(),
        sourcePackageId: null,
        sourceEntryPath: null,
        sourceQuote: null,
      });
      frontPrompt = "";
      backAnswer = "";
      await refreshLearn();
      await onRefreshEngine();
    } catch (err) {
      msg = String(err);
    }
  }

  async function removeCard(cardId: number) {
    try {
      await invoke("delete_flashcard_cmd", { cardId });
      await refreshLearn();
      await onRefreshEngine();
    } catch (err) {
      msg = String(err);
    }
  }

  async function loadSampleOrCustomCourse() {
    const payload =
      courseJson.trim() ||
      JSON.stringify({
        course_id: "ark.field.foundations",
        title: "Offline Knowledge & Radio Foundations",
        description: "Essential concepts for resilient offline communication and study.",
        lessons: [
          {
            lesson_id: "vhf-basics",
            title: "VHF Line-of-Sight & Distress",
            summary: "International VHF marine & field distress allocation.",
            reading_package_id: null,
            reading_entry_path: null,
            quiz: [
              {
                prompt: "Which VHF channel is designated globally for distress and calling?",
                options: ["Channel 6", "Channel 16 (156.8 MHz)", "Channel 72"],
                correct_index: 1,
                explanation: "Channel 16 (156.8 MHz) is the international distress, safety, and calling frequency.",
              },
            ],
          },
        ],
      });
    try {
      await invoke("import_offline_course", { rawJson: payload });
      courseJson = "";
      await refreshLearn();
      msg = "Offline course imported into SQLite.";
    } catch (err) {
      msg = String(err);
    }
  }

  $effect(() => {
    void refreshLearn();
  });
</script>

<div class="learn-page">
  <header class="learn-head">
    <div class="tabs">
      <button
        type="button"
        class={[subTab === "review" && "active"]}
        onclick={() => (subTab = "review")}
      >
        <ArkIcon name="learn-cards-horizontal" size={16} {motionTier} />
        FSRS Review ({stats.due_cards} due)
      </button>
      <button
        type="button"
        class={[subTab === "manage" && "active"]}
        onclick={() => (subTab = "manage")}
      >
        <ArkIcon name="act-card-create" size={16} {motionTier} />
        Deck &amp; Create ({stats.total_cards})
      </button>
      <button
        type="button"
        class={[subTab === "courses" && "active"]}
        onclick={() => (subTab = "courses")}
      >
        <ArkIcon name="learn-course" size={16} {motionTier} />
        Offline Courses ({courses.length})
      </button>
    </div>

    <span class="ark-mono" style="font-size:12px;color:var(--ark-ink-muted)">
      Mastered (21d+): {stats.mastered_cards}
    </span>
  </header>

  {#if subTab === "review"}
    {#if dueCards[0]}
      {#each [dueCards[0]] as card (card.card_id)}
      <div class="flashcard-stage">
        <div class="card-box">
          <div class="card-top">
            <span class="ark-mono">{card.deck_name}</span>
            <span>Stability: {card.memory.stability_days.toFixed(1)}d · Reps: {card.memory.reps}</span>
          </div>

          <h2 class="prompt">{card.front_prompt}</h2>

          {#if card.source_quote}
            <blockquote class="source-quote">“{card.source_quote}”</blockquote>
          {/if}

          {#if revealed}
            <div class="answer-area">
              <p>{card.back_answer}</p>
              {#if card.source_package_id && card.source_entry_path}
                <button
                  type="button"
                  class="ark-btn"
                  onclick={() =>
                    workspaceStore.openDocument(
                      card.source_package_id!,
                      card.source_entry_path!,
                      undefined,
                      "split",
                    )}
                >
                  <ArkIcon name="src-book" size={14} {motionTier} />
                  Open Source Article
                </button>
              {/if}
            </div>

            <div class="rating-bar">
              <button type="button" class="ark-btn rate-again" onclick={() => rateActive("again")}>
                Again
              </button>
              <button type="button" class="ark-btn" onclick={() => rateActive("hard")}>
                Hard
              </button>
              <button type="button" class="ark-btn-primary" onclick={() => rateActive("good")}>
                Good
              </button>
              <button type="button" class="ark-btn" onclick={() => rateActive("easy")}>
                Easy
              </button>
            </div>
          {:else}
            <button
              type="button"
              class="ark-btn-primary"
              style="justify-self:center;padding:9px 22px"
              onclick={() => (revealed = true)}
            >
              Show Answer
            </button>
          {/if}
        </div>
      </div>
      {/each}
    {:else}
      <div class="empty-review">
        <ArkIcon name="status-verified" size={34} {motionTier} />
        <h3>All scheduled FSRS reviews complete!</h3>
        <p>Select any quote inside the Reader or switch to Deck &amp; Create to add flashcards.</p>
      </div>
    {/if}
  {:else if subTab === "manage"}
    <div class="creator-panel">
      <div style="display:flex;gap:8px">
        <input bind:value={deckName} placeholder="Deck Name" style="width:180px" />
        <input bind:value={frontPrompt} placeholder="Front question / prompt…" style="flex:1" />
      </div>
      <textarea bind:value={backAnswer} rows="3" placeholder="Back answer…"></textarea>
      <div>
        <button type="button" class="ark-btn-primary" onclick={addCard}>
          <ArkIcon name="ui-plus" size={14} {motionTier} />
          Add Flashcard
        </button>
      </div>
    </div>

    <div class="deck-list">
      {#each allCards as c}
        <div class="deck-row">
          <div style="flex:1;min-width:0">
            <strong>{c.front_prompt}</strong>
            <div style="font-size:12px;color:var(--ark-ink-muted)">{c.back_answer}</div>
          </div>
          <span class="ark-mono" style="font-size:11px;color:var(--ark-ink-muted)">
            {c.deck_name} · S={c.memory.stability_days.toFixed(1)}d
          </span>
          <button type="button" title="Delete Card" onclick={() => removeCard(c.card_id)}>
            <ArkIcon name="ui-trash" size={14} {motionTier} />
          </button>
        </div>
      {/each}
    </div>
  {:else}
    <div class="creator-panel">
      <textarea
        bind:value={courseJson}
        rows="3"
        class="ark-mono"
        placeholder="Paste offline course JSON manifest (or leave blank to load built-in Foundation Course)…"
      ></textarea>
      <div>
        <button type="button" class="ark-btn-primary" onclick={loadSampleOrCustomCourse}>
          <ArkIcon name="act-import" size={14} {motionTier} />
          {courseJson.trim() ? "Import Course JSON" : "Load Starter Offline Course"}
        </button>
      </div>
    </div>

    <div class="deck-list">
      {#each courses as crs}
        <div class="deck-row">
          <div>
            <strong>{crs.title}</strong>
            <div style="font-size:12px;color:var(--ark-ink-muted)">
              {crs.completed_lessons} / {crs.total_lessons} lessons completed ({crs.completion_percent}%)
            </div>
          </div>
        </div>
      {/each}
    </div>
  {/if}

  {#if msg}
    <small style="color:var(--ark-ink-muted)">{msg}</small>
  {/if}
</div>

<style>
  .learn-page {
    height: 100%;
    overflow-y: auto;
    padding: 16px 20px;
    display: grid;
    gap: 14px;
    align-content: start;
  }
  .learn-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    border-bottom: 1px solid var(--ark-line);
    padding-bottom: 10px;
  }
  .tabs {
    display: flex;
    gap: 6px;
  }
  .tabs button {
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
  }
  .tabs button.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
    font-weight: 600;
  }
  .flashcard-stage {
    display: grid;
    place-items: center;
    padding: 20px 0;
  }
  .card-box {
    width: min(580px, 100%);
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius);
    padding: 24px;
    display: grid;
    gap: 16px;
  }
  .card-top {
    display: flex;
    justify-content: space-between;
    font-size: 11.5px;
    color: var(--ark-ink-muted);
  }
  .prompt {
    margin: 0;
    font-size: 20px;
    text-align: center;
  }
  .source-quote {
    margin: 0;
    padding: 8px 12px;
    border-left: 3px solid var(--ark-line-strong);
    color: var(--ark-ink-muted);
    font-size: 13px;
  }
  .answer-area {
    border-top: 1px solid var(--ark-line);
    padding-top: 14px;
    text-align: center;
    font-size: 16px;
  }
  .rating-bar {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 8px;
  }
  .rating-bar button {
    justify-content: center;
  }
  .rate-again {
    color: var(--ark-danger);
  }
  .empty-review {
    padding: 46px 20px;
    text-align: center;
    color: var(--ark-ink-muted);
    display: grid;
    justify-items: center;
    gap: 6px;
  }
  .creator-panel {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 14px;
    display: grid;
    gap: 9px;
  }
  .deck-list {
    display: grid;
    gap: 6px;
  }
  .deck-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 13px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
</style>

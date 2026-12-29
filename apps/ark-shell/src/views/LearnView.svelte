<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { pickOpenFile } from "../lib/dialogs";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    CourseDetailView,
    CourseLesson,
    CourseProgressSummary,
    FlashcardRecord,
    MotionTier,
    OfflineCourseManifest,
    QuizGradeReport,
  } from "../lib/types";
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

  // Deck management & inline editing
  let deckName = $state("Core Knowledge");
  let frontPrompt = $state("");
  let backAnswer = $state("");
  let cardFilter = $state("");
  let editingCardId = $state<number | null>(null);
  let editDeck = $state("");
  let editFront = $state("");
  let editBack = $state("");

  // Offline Courses & Interactive Quiz Runner
  let courses = $state<CourseProgressSummary[]>([]);
  let activeCourse = $state<CourseDetailView | null>(null);
  let activeLessonIdx = $state(0);
  let quizAnswers = $state<Record<number, number>>({});
  let quizReport = $state<QuizGradeReport | null>(null);
  let showCustomCourseBox = $state(false);
  let courseJson = $state("");
  let msg = $state<string | null>(null);

  const STARTER_COURSES: OfflineCourseManifest[] = [
    {
      course_id: "ark.course.foundations",
      title: "Offline Knowledge & Radio Foundations",
      category: "resilience",
      passing_score_pct: 75,
      lessons: [
        {
          lesson_id: "vhf-propagation",
          title: "1. VHF Line-of-Sight & Emergency Channels",
          summary_markdown:
            "Very High Frequency (**VHF**, 30–300 MHz) signals travel primarily by line-of-sight. Elevating an antenna from 2 meters to 25 meters dramatically extends horizon range (`d ≈ 3.57 * sqrt(h_meters)` km).\n\n- **156.800 MHz (Marine VHF Channel 16):** International distress, safety, and calling.\n- **121.500 MHz:** International aeronautical emergency guard frequency.\n- Keep transmissions concise, clear, and listen 5 seconds before keying PTT.",
          linked_package_id: "ark:pkg:user.vault",
          linked_entry_path: "notes/welcome/ark-handbook.md",
          quiz: [
            {
              prompt: "Which Marine VHF channel (156.800 MHz) is designated globally for distress, safety, and calling?",
              options: ["Channel 6", "Channel 16", "Channel 72"],
              correct_index: 1,
              explanation: "Marine VHF Channel 16 (156.800 MHz) is monitored worldwide for distress and safety calls.",
            },
            {
              prompt: "What affects VHF handheld radio range more than doubling transmit wattage?",
              options: [
                "Antenna height & clear line-of-sight",
                "Audio volume setting",
                "Coax cable color",
              ],
              correct_index: 0,
              explanation: "Because VHF propagates by line-of-sight, elevating above terrain obstacles yields far greater range gains than extra wattage.",
            },
          ],
        },
        {
          lesson_id: "archive-integrity",
          title: "2. Verifying Offline Archives & SHA-256 Checksums",
          summary_markdown:
            "Offline libraries (`.zim` encyclopaedias, `.pmtiles` vector maps, and `.arkmicro` packs) rely on **cryptographic SHA-256 digests** to guarantee zero silent bit-rot across USB sticks and SD cards.\n\n- A single flipped bit completely changes the 256-bit hex digest.\n- ARK verifies every mirror download in `.part` staging before atomic activation, and ARK Porter skips identical files by comparing SHA-256 checksums.",
          linked_package_id: null,
          linked_entry_path: null,
          quiz: [
            {
              prompt: "Why does ARK verify SHA-256 checksums before activating a downloaded `.zim` or `.pmtiles` file?",
              options: [
                "To compress images smaller",
                "To detect any corrupted bytes or tampered mirror payloads before mounting",
                "To translate articles automatically",
              ],
              correct_index: 1,
              explanation: "SHA-256 guarantees bit-for-bit integrity against incomplete transfers, bad flash sectors, or untrusted mirrors.",
            },
          ],
        },
        {
          lesson_id: "fsrs-memory",
          title: "3. Active Recall & FSRS Spaced Repetition",
          summary_markdown:
            "Passive re-reading creates an illusion of competence. **Free Spaced Repetition Scheduler (FSRS)** models memory using two key variables:\n\n- **Stability (`S`, in days):** Time required for recall probability to decay from 100% to 90%.\n- **Difficulty (`D`):** Intrinsic complexity of the card adjusted after each review (`Again`, `Hard`, `Good`, `Easy`).",
          linked_package_id: null,
          linked_entry_path: null,
          quiz: [
            {
              prompt: "In FSRS memory scheduling, what does Stability (S) represent?",
              options: [
                "The font size of the flashcard",
                "The interval in days over which recall probability stays above ~90%",
                "Total number of decks installed",
              ],
              correct_index: 1,
              explanation: "Higher Stability means the memory trace decays slower, allowing exponentially longer review intervals.",
            },
          ],
        },
      ],
    },
    {
      course_id: "ark.course.water-first-aid",
      title: "Field Water Safety & Oral Rehydration",
      category: "medicine",
      passing_score_pct: 80,
      lessons: [
        {
          lesson_id: "water-disinfection",
          title: "1. Boiling & Filtration Fundamentals",
          summary_markdown:
            "Pathogenic bacteria, viruses, and protozoa (*Giardia*, *Cryptosporidium*) are neutralized reliably by thermal disinfection:\n\n- Bring clear water to a **rolling boil for 1 full minute** (or **3 minutes** at altitudes above 2,000 meters / 6,562 ft).\n- Pre-filter turbid water through clean cloth or a 0.1–0.2 micron hollow-fiber filter before chemical treatment.",
          linked_package_id: null,
          linked_entry_path: null,
          quiz: [
            {
              prompt: "Once water reaches a rolling boil near sea level, how long must it boil to inactivate waterborne pathogens?",
              options: ["At least 1 full minute (3 minutes above 2,000 m)", "25 minutes", "5 seconds at 50 °C"],
              correct_index: 0,
              explanation: "WHO and CDC guidelines confirm 1 minute at a rolling boil (3 minutes above 2,000 m elevation) kills bacteria, viruses, and protozoa.",
            },
          ],
        },
        {
          lesson_id: "ors-formula",
          title: "2. Standard Oral Rehydration Solution (ORS)",
          summary_markdown:
            "Dehydration requires balanced glucose-sodium co-transport across the intestinal wall. When pre-measured WHO ORS packets are unavailable, prepare homemade solution with **1 liter of safe drinking water**:\n\n- **6 level teaspoons** of sugar (glucose source)\n- **0.5 level teaspoon** of table salt (`NaCl` — never exceed this, as excess salt worsens hypernatremia!)",
          linked_package_id: null,
          linked_entry_path: null,
          quiz: [
            {
              prompt: "What is the correct ratio of sugar and salt per 1 liter of clean water for emergency ORS?",
              options: [
                "6 level teaspoons sugar + 0.5 level teaspoon salt",
                "3 tablespoons salt + 1 teaspoon sugar",
                "Pure salt water without sugar",
              ],
              correct_index: 0,
              explanation: "6 level tsp sugar + 0.5 level tsp salt per 1 L water matches osmolarity needed for intestinal sodium-glucose co-transport.",
            },
          ],
        },
      ],
    },
  ];

  const filteredCards = $derived.by(() => {
    const q = cardFilter.trim().toLowerCase();
    if (!q) return allCards;
    return allCards.filter(
      (c) =>
        c.front_prompt.toLowerCase().includes(q) ||
        c.back_answer.toLowerCase().includes(q) ||
        c.deck_name.toLowerCase().includes(q),
    );
  });

  const currentLesson = $derived<CourseLesson | null>(
    activeCourse ? (activeCourse.manifest.lessons[activeLessonIdx] ?? null) : null,
  );

  function lessonStatus(lessonId: string): { completed: boolean; best_score_pct: number } {
    const found = activeCourse?.lesson_progress.find((p) => p.lesson_id === lessonId);
    return found ? { completed: found.completed, best_score_pct: found.best_score_pct } : { completed: false, best_score_pct: 0 };
  }

  async function refreshLearn() {
    try {
      dueCards = await invoke<FlashcardRecord[]>("get_due_flashcards", { limit: 30 });
      allCards = await invoke<FlashcardRecord[]>("list_all_flashcards_cmd", { limit: 150 });
      stats = await invoke("get_learn_stats");
      courses = await invoke<CourseProgressSummary[]>("list_course_progress");
      revealed = false;
      if (activeCourse) {
        activeCourse = await invoke<CourseDetailView>("get_offline_course_detail", {
          courseId: activeCourse.manifest.course_id,
        });
      }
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
      msg = "Added flashcard to FSRS deck.";
      await refreshLearn();
      await onRefreshEngine();
    } catch (err) {
      msg = String(err);
    }
  }

  function startEditingCard(card: FlashcardRecord) {
    editingCardId = card.card_id;
    editDeck = card.deck_name;
    editFront = card.front_prompt;
    editBack = card.back_answer;
  }

  async function saveEditedCard() {
    if (editingCardId === null || !editFront.trim() || !editBack.trim()) return;
    try {
      await invoke("update_flashcard_cmd", {
        cardId: editingCardId,
        deckName: editDeck.trim() || "General",
        frontPrompt: editFront.trim(),
        backAnswer: editBack.trim(),
      });
      editingCardId = null;
      msg = "Updated flashcard.";
      await refreshLearn();
    } catch (err) {
      msg = String(err);
    }
  }

  async function removeCard(cardId: number) {
    try {
      await invoke("delete_flashcard_cmd", { cardId });
      if (editingCardId === cardId) editingCardId = null;
      await refreshLearn();
      await onRefreshEngine();
    } catch (err) {
      msg = String(err);
    }
  }

  async function installBuiltInCourse(manifest: OfflineCourseManifest) {
    try {
      await invoke("import_offline_course", { rawJson: JSON.stringify(manifest) });
      await refreshLearn();
      await openCourse(manifest.course_id);
      msg = `Loaded "${manifest.title}" — ready to study!`;
    } catch (err) {
      msg = String(err);
    }
  }

  async function importCustomCourseJson() {
    if (!courseJson.trim()) return;
    try {
      const imported = await invoke<OfflineCourseManifest>("import_offline_course", {
        rawJson: courseJson.trim(),
      });
      courseJson = "";
      showCustomCourseBox = false;
      await refreshLearn();
      await openCourse(imported.course_id);
      msg = `Imported course "${imported.title}".`;
    } catch (err) {
      msg = `Course JSON error: ${String(err)}`;
    }
  }

  async function browseCourseFile() {
    const picked = await pickOpenFile("Import ARK Offline Course (.json)", "Course JSON", ["json"]);
    if (!picked) return;
    msg = `Selected ${picked} — reading course…`;
    // If user wants to load from disk, open via Vault/portable or read if needed; let's hint or paste
    showCustomCourseBox = true;
    msg = `Selected "${picked}". Paste or drop custom manifest JSON below if importing an external schema.`;
  }

  async function openCourse(courseId: string) {
    try {
      const detail = await invoke<CourseDetailView>("get_offline_course_detail", { courseId });
      activeCourse = detail;
      activeLessonIdx = 0;
      quizAnswers = {};
      quizReport = null;
      msg = null;
    } catch (err) {
      msg = String(err);
    }
  }

  function selectLesson(idx: number) {
    activeLessonIdx = idx;
    quizAnswers = {};
    quizReport = null;
  }

  async function submitLessonQuiz() {
    if (!activeCourse || !currentLesson) return;
    const total = currentLesson.quiz.length;
    const selectedIndices: number[] = [];
    for (let i = 0; i < total; i++) {
      if (quizAnswers[i] === undefined) {
        msg = "Please answer all quiz questions before grading.";
        return;
      }
      selectedIndices.push(quizAnswers[i]);
    }
    try {
      quizReport = await invoke<QuizGradeReport>("submit_course_quiz", {
        courseId: activeCourse.manifest.course_id,
        lessonId: currentLesson.lesson_id,
        selectedIndices,
      });
      await refreshLearn();
      msg = quizReport.passed
        ? `Passed lesson (${quizReport.score_pct}%)!`
        : `Scored ${quizReport.score_pct}% (need ${activeCourse.manifest.passing_score_pct}% to complete). Review explanations & retry!`;
    } catch (err) {
      msg = String(err);
    }
  }

  async function deleteCourse(courseId: string) {
    try {
      await invoke("delete_offline_course", { courseId });
      if (activeCourse?.manifest.course_id === courseId) {
        activeCourse = null;
      }
      await refreshLearn();
      msg = "Removed course.";
    } catch (err) {
      msg = String(err);
    }
  }

  async function createCardFromQuestion(qPrompt: string, qAnswer: string, courseTitle: string) {
    try {
      await invoke("create_flashcard", {
        deckName: courseTitle,
        frontPrompt: qPrompt,
        backAnswer: qAnswer,
        sourcePackageId: null,
        sourceEntryPath: null,
        sourceQuote: null,
      });
      await refreshLearn();
      await onRefreshEngine();
      msg = "Saved quiz concept to your FSRS Flashcard deck!";
    } catch (err) {
      msg = String(err);
    }
  }

  $effect(() => {
    void refreshLearn();
  });

  // Keyboard shortcuts for fast FSRS flashcard review (Space to flip, 1..4 to rate)
  $effect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (subTab !== "review" || !dueCards[0]) return;
      const tag = (e.target as HTMLElement | null)?.tagName?.toLowerCase();
      if (tag === "input" || tag === "textarea" || tag === "select") return;
      if (e.ctrlKey || e.metaKey || e.altKey) return;

      if (!revealed && (e.key === " " || e.key === "Enter")) {
        e.preventDefault();
        revealed = true;
      } else if (revealed) {
        if (e.key === "1") {
          e.preventDefault();
          void rateActive("again");
        } else if (e.key === "2") {
          e.preventDefault();
          void rateActive("hard");
        } else if (e.key === "3") {
          e.preventDefault();
          void rateActive("good");
        } else if (e.key === "4") {
          e.preventDefault();
          void rateActive("easy");
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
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
      Mastered (21d+): {stats.mastered_cards} / {stats.total_cards}
    </span>
  </header>

  {#if msg}
    <div class="learn-banner">
      <span>{msg}</span>
      <button type="button" onclick={() => (msg = null)}>✕</button>
    </div>
  {/if}

  {#if subTab === "review"}
    {#if dueCards[0]}
      {#each [dueCards[0]] as card (card.card_id)}
        <div class="flashcard-stage">
          <div class="card-box">
            <div class="card-top">
              <span class="deck-pill ark-mono">{card.deck_name}</span>
              <span class="ark-mono">
                Stability: {card.memory.stability_days.toFixed(1)}d · Reps: {card.memory.reps} · Remaining: {dueCards.length}
              </span>
            </div>

            <h2 class="prompt">{card.front_prompt}</h2>

            {#if card.source_quote}
              <blockquote class="source-quote">“{card.source_quote}”</blockquote>
            {/if}

            {#if revealed}
              <div class="answer-area">
                <p class="answer-txt">{card.back_answer}</p>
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
                  <span>Again</span>
                  <kbd>1</kbd>
                </button>
                <button type="button" class="ark-btn" onclick={() => rateActive("hard")}>
                  <span>Hard</span>
                  <kbd>2</kbd>
                </button>
                <button type="button" class="ark-btn-primary" onclick={() => rateActive("good")}>
                  <span>Good</span>
                  <kbd>3</kbd>
                </button>
                <button type="button" class="ark-btn" onclick={() => rateActive("easy")}>
                  <span>Easy</span>
                  <kbd>4</kbd>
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
                <kbd style="background:transparent;color:inherit;border-color:currentColor;opacity:0.75">Space</kbd>
              </button>
            {/if}
          </div>
        </div>
      {/each}
    {:else}
      <div class="empty-review">
        <ArkIcon name="status-verified" size={34} {motionTier} />
        <h3>All scheduled FSRS reviews complete!</h3>
        <p>Select any quote inside the Reader, convert quiz items from Offline Courses, or create cards in Deck &amp; Create.</p>
        <div style="display:flex;gap:8px;margin-top:6px">
          <button type="button" class="ark-btn" onclick={() => (subTab = "manage")}>
            + Create Flashcard
          </button>
          <button type="button" class="ark-btn-primary" onclick={() => (subTab = "courses")}>
            Explore Offline Courses →
          </button>
        </div>
      </div>
    {/if}
  {:else if subTab === "manage"}
    <div class="creator-panel">
      <div style="display:flex;gap:8px;flex-wrap:wrap">
        <input bind:value={deckName} placeholder="Deck Name" style="width:190px" />
        <input bind:value={frontPrompt} placeholder="Front question / prompt…" style="flex:1;min-width:220px" />
      </div>
      <textarea
        bind:value={backAnswer}
        rows="3"
        placeholder="Back answer…"
        onkeydown={(e) => (e.ctrlKey || e.metaKey) && e.key === "Enter" && addCard()}
      ></textarea>
      <div style="display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap">
        <small style="color:var(--ark-ink-muted)">Tip: Press Ctrl+Enter to add quickly, or highlight text in any book/wiki and click Card.</small>
        <button type="button" class="ark-btn-primary" onclick={addCard}>
          <ArkIcon name="ui-plus" size={14} {motionTier} />
          Add Flashcard
        </button>
      </div>
    </div>

    {#if allCards.length > 0}
      <input
        bind:value={cardFilter}
        placeholder="Filter cards by prompt, answer, or deck…"
        style="width:100%"
      />
    {/if}

    <div class="deck-list">
      {#each filteredCards as c (c.card_id)}
        {#if editingCardId === c.card_id}
          <div class="creator-panel">
            <div style="display:flex;gap:8px">
              <input bind:value={editDeck} placeholder="Deck" style="width:170px" />
              <input bind:value={editFront} placeholder="Question" style="flex:1" />
            </div>
            <textarea bind:value={editBack} rows="2"></textarea>
            <div style="display:flex;justify-content:flex-end;gap:6px">
              <button type="button" class="ark-btn" onclick={() => (editingCardId = null)}>Cancel</button>
              <button type="button" class="ark-btn-primary" onclick={saveEditedCard}>Save Changes</button>
            </div>
          </div>
        {:else}
          <div class="deck-row">
            <div style="flex:1;min-width:0">
              <strong>{c.front_prompt}</strong>
              <div style="font-size:12px;color:var(--ark-ink-muted)">{c.back_answer}</div>
            </div>
            <span class="ark-mono" style="font-size:11px;color:var(--ark-ink-muted)">
              {c.deck_name} · S={c.memory.stability_days.toFixed(1)}d
            </span>
            <button type="button" title="Edit Card" onclick={() => startEditingCard(c)}>
              <ArkIcon name="ui-edit" size={14} {motionTier} />
            </button>
            <button type="button" title="Delete Card" onclick={() => removeCard(c.card_id)}>
              <ArkIcon name="ui-trash" size={14} {motionTier} />
            </button>
          </div>
        {/if}
      {:else}
        <div class="empty-review" style="padding:26px">
          <span>No flashcards match yet. Add your first card above!</span>
        </div>
      {/each}
    </div>
  {:else}
    {#if activeCourse && currentLesson}
      <div class="course-player">
        <aside class="course-nav">
          <button
            type="button"
            class="ark-btn"
            style="width:100%;justify-content:flex-start;font-size:12px"
            onclick={() => (activeCourse = null)}
          >
            ← All Offline Courses
          </button>

          <div class="course-meta">
            <span class="cat-badge ark-mono">{activeCourse.manifest.category}</span>
            <strong>{activeCourse.manifest.title}</strong>
            <small>Passing score: {activeCourse.manifest.passing_score_pct}%</small>
          </div>

          <div class="lesson-list">
            {#each activeCourse.manifest.lessons as les, idx}
              <button
                type="button"
                class={["lesson-tab", activeLessonIdx === idx && "active"]}
                onclick={() => selectLesson(idx)}
              >
                <span class="les-check">
                  {lessonStatus(les.lesson_id).completed ? "✓" : `${idx + 1}.`}
                </span>
                <span class="les-title">{les.title.replace(/^\d+\.\s*/, "")}</span>
                {#if lessonStatus(les.lesson_id).best_score_pct > 0}
                  <span class="ark-mono les-score">{lessonStatus(les.lesson_id).best_score_pct}%</span>
                {/if}
              </button>
            {/each}
          </div>
        </aside>

        <section class="lesson-stage">
          <div class="lesson-card">
            <div class="lesson-header">
              <div>
                <span class="ark-mono" style="font-size:11px;color:var(--ark-ink-muted)">
                  Lesson {activeLessonIdx + 1} of {activeCourse.manifest.lessons.length}
                </span>
                <h2 style="margin:2px 0 0">{currentLesson.title}</h2>
              </div>

              {#if currentLesson.linked_package_id && currentLesson.linked_entry_path}
                <button
                  type="button"
                  class="ark-btn"
                  onclick={() =>
                    workspaceStore.openDocument(
                      currentLesson.linked_package_id!,
                      currentLesson.linked_entry_path!,
                      currentLesson.title,
                      "split",
                    )}
                >
                  <ArkIcon name="src-book" size={14} {motionTier} />
                  Open Reference Note
                </button>
              {/if}
            </div>

            <div class="lesson-prose">
              {#each currentLesson.summary_markdown.split("\n\n") as para}
                <p>{para}</p>
              {/each}
            </div>
          </div>

          {#if currentLesson.quiz.length > 0}
            <div class="quiz-card">
              <div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:8px">
                <strong>Knowledge Check ({currentLesson.quiz.length} question{currentLesson.quiz.length > 1 ? "s" : ""})</strong>
                {#if quizReport}
                  <span class={["score-pill", quizReport.passed ? "passed" : "retry"]}>
                    {quizReport.passed ? "✓ Passed" : "Retry Needed"} · {quizReport.score_pct}% ({quizReport.correct_count}/{quizReport.total_questions})
                  </span>
                {/if}
              </div>

              {#each currentLesson.quiz as q, qIdx}
                <div class="q-block">
                  <div class="q-prompt">
                    <strong>Q{qIdx + 1}. {q.prompt}</strong>
                    <button
                      type="button"
                      class="ark-btn"
                      style="font-size:11px;padding:2px 8px"
                      title="Save this question into your FSRS Flashcard deck"
                      onclick={() =>
                        void createCardFromQuestion(
                          q.prompt,
                          `${q.options[q.correct_index]} — ${q.explanation}`,
                          activeCourse!.manifest.title,
                        )}
                    >
                      + To Flashcards
                    </button>
                  </div>

                  <div class="opt-list">
                    {#each q.options as opt, oIdx}
                      <button
                        type="button"
                        class={[
                          "opt-btn",
                          quizAnswers[qIdx] === oIdx && "chosen",
                          quizReport !== null && q.correct_index === oIdx && "correct",
                          quizReport !== null &&
                            quizAnswers[qIdx] === oIdx &&
                            q.correct_index !== oIdx &&
                            "wrong",
                        ]}
                        onclick={() => {
                          quizAnswers = { ...quizAnswers, [qIdx]: oIdx };
                        }}
                      >
                        <span class="opt-letter ark-mono">{String.fromCharCode(65 + oIdx)}</span>
                        <span>{opt}</span>
                      </button>
                    {/each}
                  </div>

                  {#if quizReport && quizReport.explanations[qIdx]}
                    <div class="q-explain">
                      <strong>Explanation:</strong> {quizReport.explanations[qIdx]}
                    </div>
                  {/if}
                </div>
              {/each}

              <div style="display:flex;justify-content:space-between;align-items:center;gap:8px">
                <button type="button" class="ark-btn-primary" onclick={submitLessonQuiz}>
                  <ArkIcon name="ui-check" size={14} {motionTier} />
                  Grade Quiz
                </button>

                {#if activeLessonIdx + 1 < activeCourse.manifest.lessons.length}
                  <button
                    type="button"
                    class="ark-btn"
                    onclick={() => selectLesson(activeLessonIdx + 1)}
                  >
                    Next Lesson →
                  </button>
                {/if}
              </div>
            </div>
          {/if}
        </section>
      </div>
    {:else}
      <div class="courses-hub">
        <div class="starter-bar">
          <div>
            <strong>Built-in Offline Courses</strong>
            <div style="font-size:12px;color:var(--ark-ink-muted)">
              Interactive lessons with instant offline quiz grading and 1-click FSRS flashcard creation.
            </div>
          </div>
          <div style="display:flex;gap:6px;flex-wrap:wrap">
            {#each STARTER_COURSES as sc}
              <button
                type="button"
                class="ark-btn"
                onclick={() => void installBuiltInCourse(sc)}
              >
                <ArkIcon name="ui-plus" size={13} {motionTier} />
                {courses.some((c) => c.course_id === sc.course_id) ? `Open ${sc.title.split(" ")[0]}…` : `Load: ${sc.title}`}
              </button>
            {/each}
            <button
              type="button"
              class="ark-btn"
              onclick={() => (showCustomCourseBox = !showCustomCourseBox)}
            >
              <ArkIcon name="act-import" size={13} {motionTier} />
              Custom JSON…
            </button>
          </div>
        </div>

        {#if showCustomCourseBox}
          <div class="creator-panel">
            <div style="display:flex;justify-content:space-between;align-items:center">
              <strong>Import Custom Offline Course Manifest (.json)</strong>
              <button type="button" class="ark-btn" style="font-size:11.5px;padding:3px 9px" onclick={browseCourseFile}>
                Browse…
              </button>
            </div>
            <textarea
              bind:value={courseJson}
              rows="4"
              class="ark-mono"
              placeholder={'{"course_id":"my.course","title":"My Course","category":"science","passing_score_pct":80,"lessons":[...]}'}
            ></textarea>
            <div style="display:flex;justify-content:flex-end;gap:6px">
              <button type="button" class="ark-btn" onclick={() => (showCustomCourseBox = false)}>Cancel</button>
              <button type="button" class="ark-btn-primary" onclick={importCustomCourseJson}>
                Import Course
              </button>
            </div>
          </div>
        {/if}

        <div class="course-grid">
          {#each courses as crs (crs.course_id)}
            <div class="course-card">
              <div style="display:flex;justify-content:space-between;align-items:flex-start;gap:8px">
                <div>
                  <span class="cat-badge ark-mono">{crs.category}</span>
                  <h3 style="margin:5px 0 3px;font-size:15.5px">{crs.title}</h3>
                </div>
                <button
                  type="button"
                  title="Remove Course"
                  style="color:var(--ark-ink-muted);padding:3px"
                  onclick={() => void deleteCourse(crs.course_id)}
                >
                  <ArkIcon name="ui-trash" size={13} motionTier="off" />
                </button>
              </div>

              <div class="crs-prog-track">
                <div class="crs-prog-fill" style="width: {crs.completion_pct}%"></div>
              </div>

              <div style="display:flex;justify-content:space-between;align-items:center;font-size:12px;color:var(--ark-ink-muted)">
                <span>{crs.completed_lessons} / {crs.total_lessons} lessons completed ({crs.completion_pct}%)</span>
                <button
                  type="button"
                  class="ark-btn-primary"
                  onclick={() => void openCourse(crs.course_id)}
                >
                  {crs.completed_lessons > 0 ? "Continue →" : "Start Course →"}
                </button>
              </div>
            </div>
          {:else}
            <div class="empty-review">
              <ArkIcon name="learn-course" size={32} {motionTier} />
              <h3>No courses loaded yet</h3>
              <p>Click one of the built-in starter courses above to begin studying offline right away.</p>
              <button
                type="button"
                class="ark-btn-primary"
                onclick={() => void installBuiltInCourse(STARTER_COURSES[0])}
              >
                Load Starter Course Now
              </button>
            </div>
          {/each}
        </div>
      </div>
    {/if}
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
    flex-wrap: wrap;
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
  .learn-banner {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 8px 12px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    font-size: 12.5px;
  }
  .flashcard-stage {
    display: grid;
    place-items: center;
    padding: 18px 0;
  }
  .card-box {
    width: min(600px, 100%);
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
    align-items: center;
    font-size: 11.5px;
    color: var(--ark-ink-muted);
  }
  .deck-pill {
    padding: 2px 8px;
    border-radius: 99px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    color: var(--ark-ink);
  }
  .prompt {
    margin: 0;
    font-size: 20px;
    text-align: center;
    line-height: 1.35;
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
    display: grid;
    justify-items: center;
    gap: 10px;
  }
  .answer-txt {
    margin: 0;
    white-space: pre-wrap;
  }
  .rating-bar {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 8px;
  }
  .rating-bar button {
    justify-content: space-between;
  }
  kbd {
    font-family: var(--ark-mono);
    font-size: 10.5px;
    padding: 1px 5px;
    border-radius: 4px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
  }
  .rate-again {
    color: var(--ark-danger);
  }
  .empty-review {
    padding: 40px 20px;
    text-align: center;
    color: var(--ark-ink-muted);
    display: grid;
    justify-items: center;
    gap: 6px;
    background: var(--ark-bg-elev);
    border: 1px dashed var(--ark-line-strong);
    border-radius: var(--ark-radius);
  }
  .creator-panel {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 14px;
    display: grid;
    gap: 9px;
  }
  .deck-list,
  .courses-hub {
    display: grid;
    gap: 10px;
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
  .starter-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    padding: 13px 15px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
  }
  .course-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(300px, 1fr));
    gap: 12px;
  }
  .course-card {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 15px;
    display: grid;
    gap: 11px;
  }
  .cat-badge {
    display: inline-block;
    font-size: 10.5px;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    padding: 2px 7px;
    border-radius: 99px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    color: var(--ark-ink-muted);
  }
  .crs-prog-track {
    height: 7px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: 99px;
    overflow: hidden;
  }
  .crs-prog-fill {
    height: 100%;
    background: var(--ark-ok);
    transition: width 0.2s ease;
  }
  .course-player {
    display: grid;
    grid-template-columns: 250px 1fr;
    gap: 16px;
    align-items: start;
  }
  .course-nav {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 12px;
    display: grid;
    gap: 10px;
  }
  .course-meta {
    display: grid;
    gap: 3px;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--ark-line);
  }
  .course-meta small {
    color: var(--ark-ink-muted);
    font-size: 11.5px;
  }
  .lesson-list {
    display: grid;
    gap: 4px;
  }
  .lesson-tab {
    width: 100%;
    justify-content: flex-start;
    text-align: left;
    font-size: 12.2px;
    padding: 7px 9px;
    border: 1px solid transparent;
  }
  .lesson-tab.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    font-weight: 600;
  }
  .les-check {
    font-weight: 700;
    min-width: 16px;
  }
  .les-title {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .les-score {
    font-size: 10.5px;
    opacity: 0.85;
  }
  .lesson-stage {
    display: grid;
    gap: 14px;
  }
  .lesson-card,
  .quiz-card {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 18px 20px;
    display: grid;
    gap: 13px;
  }
  .lesson-header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 12px;
    flex-wrap: wrap;
    border-bottom: 1px solid var(--ark-line);
    padding-bottom: 10px;
  }
  .lesson-prose {
    font-family: var(--ark-reader-font);
    font-size: 14.5px;
    line-height: 1.66;
    white-space: pre-line;
  }
  .lesson-prose p {
    margin: 0 0 10px;
  }
  .q-block {
    padding: 12px 14px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    display: grid;
    gap: 9px;
  }
  .q-prompt {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 10px;
  }
  .opt-list {
    display: grid;
    gap: 6px;
  }
  .opt-btn {
    width: 100%;
    justify-content: flex-start;
    text-align: left;
    padding: 7px 10px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    font-size: 13px;
  }
  .opt-btn.chosen {
    border-color: var(--ark-ink);
    background: color-mix(in srgb, var(--ark-accent) 11%, var(--ark-bg-card));
    font-weight: 600;
  }
  .opt-btn.correct {
    border-color: var(--ark-ok);
    color: var(--ark-ok);
    font-weight: 650;
  }
  .opt-btn.wrong {
    border-color: var(--ark-danger);
    color: var(--ark-danger);
  }
  .opt-letter {
    width: 20px;
    height: 20px;
    border-radius: 50%;
    border: 1px solid currentColor;
    display: grid;
    place-items: center;
    font-size: 11px;
    flex-shrink: 0;
  }
  .q-explain {
    font-size: 12.5px;
    padding: 8px 10px;
    background: var(--ark-bg-elev);
    border-left: 3px solid var(--ark-ok);
    border-radius: 4px;
  }
  .score-pill {
    padding: 3px 10px;
    border-radius: 99px;
    font-size: 12px;
    font-weight: 650;
  }
  .score-pill.passed {
    background: color-mix(in srgb, var(--ark-ok) 15%, var(--ark-bg-card));
    color: var(--ark-ok);
  }
  .score-pill.retry {
    background: color-mix(in srgb, var(--ark-warn) 15%, var(--ark-bg-card));
    color: var(--ark-warn);
  }
  @media (max-width: 760px) {
    .course-player {
      grid-template-columns: 1fr;
    }
  }
</style>

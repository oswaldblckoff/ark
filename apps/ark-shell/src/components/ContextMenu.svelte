<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { themeStore } from "../lib/theme.svelte";
  import { collectLeaves, workspaceStore } from "../lib/workspace.svelte";
  import type { MotionTier, SavedNoteSummary } from "../lib/types";
  import ArkIcon from "./ArkIcon.svelte";

  interface Props {
    motionTier: MotionTier;
    onOpenOmnibar: () => void;
    onOpenQuickCapture?: () => void;
    onRefreshEngine: () => Promise<void>;
  }

  let { motionTier, onOpenOmnibar, onOpenQuickCapture, onRefreshEngine }: Props = $props();

  interface MenuActionItem {
    id: string;
    label: string;
    icon: string;
    shortcut?: string;
    danger?: boolean;
    disabled?: boolean;
    separatorBefore?: boolean;
    run: () => void | Promise<void>;
  }

  let visible = $state(false);
  let headerTitle = $state("ARK Workspace");
  let rawX = $state(0);
  let rawY = $state(0);
  let clampedX = $state(0);
  let clampedY = $state(0);
  let items = $state<MenuActionItem[]>([]);
  let focusIdx = $state(-1);
  let toastMsg = $state<string | null>(null);
  let toastTimer: ReturnType<typeof setTimeout> | null = null;
  let menuEl = $state<HTMLDivElement | null>(null);

  function showQuickToast(msg: string) {
    toastMsg = msg;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toastMsg = null;
    }, 2400);
  }

  function closeMenu() {
    visible = false;
    focusIdx = -1;
  }

  function updateInputValue(
    el: HTMLInputElement | HTMLTextAreaElement,
    nextVal: string,
    cursorPos: number,
  ) {
    el.focus();
    el.value = nextVal;
    try {
      el.setSelectionRange(cursorPos, cursorPos);
    } catch {}
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  }

  function buildContextItems(target: HTMLElement | null): {
    title: string;
    actions: MenuActionItem[];
  } {
    const isMobile = themeStore.isMobile;
    const sc = themeStore.config.shortcuts;
    const actions: MenuActionItem[] = [];
    let title = "ARK Workspace";

    // 1. Editable text input or textarea
    const editable = target?.closest(
      'textarea, input:not([type="checkbox"]):not([type="radio"]):not([type="range"]):not([type="button"])',
    ) as HTMLInputElement | HTMLTextAreaElement | null;

    if (editable) {
      const isMarkdownStudio = editable.classList.contains("md-area");
      title = isMarkdownStudio ? "Markdown Note Editor" : "Text Input";
      const isReadOnly = editable.readOnly || editable.disabled;
      const start = editable.selectionStart ?? 0;
      const end = editable.selectionEnd ?? 0;
      const hasRange = end > start;
      const selectedSlice = hasRange ? editable.value.slice(start, end) : "";

      if (!isReadOnly) {
        actions.push({
          id: "cut",
          label: "Cut",
          icon: "ui-edit",
          shortcut: "Ctrl+X",
          disabled: !hasRange,
          run: async () => {
            if (!hasRange) return;
            await navigator.clipboard.writeText(selectedSlice).catch(() => {});
            const next = editable.value.slice(0, start) + editable.value.slice(end);
            updateInputValue(editable, next, start);
          },
        });
      }

      actions.push({
        id: "copy",
        label: hasRange ? "Copy Selection" : "Copy Field Text",
        icon: "ui-copy",
        shortcut: "Ctrl+C",
        disabled: editable.value.length === 0,
        run: async () => {
          const textToCopy = hasRange ? selectedSlice : editable.value;
          await navigator.clipboard.writeText(textToCopy).catch(() => {});
          showQuickToast("Copied to clipboard");
        },
      });

      if (!isReadOnly) {
        actions.push({
          id: "paste",
          label: "Paste",
          icon: "act-import",
          shortcut: "Ctrl+V",
          run: async () => {
            try {
              const clip = await navigator.clipboard.readText();
              if (!clip) return;
              const s = editable.selectionStart ?? editable.value.length;
              const ePos = editable.selectionEnd ?? editable.value.length;
              const next = editable.value.slice(0, s) + clip + editable.value.slice(ePos);
              updateInputValue(editable, next, s + clip.length);
            } catch {
              showQuickToast("Use Ctrl+V to paste");
            }
          },
        });
      }

      actions.push({
        id: "select-all",
        label: "Select All",
        icon: "act-filter",
        shortcut: "Ctrl+A",
        disabled: editable.value.length === 0,
        run: () => {
          editable.focus();
          editable.select();
        },
      });

      if (isMarkdownStudio && !isReadOnly) {
        actions.push({
          id: "md-wikilink",
          label: hasRange ? `Link [[${selectedSlice.slice(0, 22)}]]` : "Insert [[WikiLink]]",
          icon: "act-graph-jump",
          separatorBefore: true,
          run: () => {
            const s = editable.selectionStart ?? editable.value.length;
            const ePos = editable.selectionEnd ?? editable.value.length;
            const inner = editable.value.slice(s, ePos) || "Concept Title";
            const wrapped = `[[${inner}]]`;
            const next = editable.value.slice(0, s) + wrapped + editable.value.slice(ePos);
            updateInputValue(editable, next, s + wrapped.length);
          },
        });
        actions.push({
          id: "md-task",
          label: "Insert Checklist Item",
          icon: "ui-check",
          run: () => {
            const s = editable.selectionStart ?? editable.value.length;
            const ePos = editable.selectionEnd ?? editable.value.length;
            const inner = editable.value.slice(s, ePos) || "Task item";
            const snippet = `- [ ] ${inner}`;
            const next = editable.value.slice(0, s) + snippet + editable.value.slice(ePos);
            updateInputValue(editable, next, s + snippet.length);
          },
        });
      }

      if (!isReadOnly && editable.value.length > 0 && !isMarkdownStudio) {
        actions.push({
          id: "clear-field",
          label: "Clear Field",
          icon: "ui-close",
          separatorBefore: true,
          run: () => updateInputValue(editable, "", 0),
        });
      }

      return { title, actions };
    }

    // 2. Selected text anywhere in Reader, Vault preview, Courses, or Console
    const pageSelection = window.getSelection()?.toString().trim() ?? "";
    if (pageSelection.length > 0) {
      const preview =
        pageSelection.length > 28 ? `${pageSelection.slice(0, 28)}…` : pageSelection;
      title = `Selection · “${preview}”`;

      actions.push({
        id: "sel-copy",
        label: "Copy Selected Text",
        icon: "ui-copy",
        shortcut: "Ctrl+C",
        run: async () => {
          await navigator.clipboard.writeText(pageSelection).catch(() => {});
          showQuickToast("Copied selection");
        },
      });

      actions.push({
        id: "sel-lookup",
        label: "Search Across Library",
        icon: "act-search",
        run: () => {
          const querySlice = pageSelection.slice(0, 110);
          workspaceStore.openView("library", {
            subTab: "documents",
            initialQuery: querySlice,
            inSplit: isMobile ? undefined : "row",
          });
        },
      });

      actions.push({
        id: "sel-speak",
        label:
          typeof window !== "undefined" && window.speechSynthesis?.speaking
            ? "Stop Reading Aloud"
            : "Read Selection Aloud (Offline Voice)",
        icon: "act-play",
        run: () => {
          if (typeof window === "undefined" || !("speechSynthesis" in window)) {
            showQuickToast("Offline speech synthesis unavailable on this OS");
            return;
          }
          if (window.speechSynthesis.speaking) {
            window.speechSynthesis.cancel();
            return;
          }
          const utt = new SpeechSynthesisUtterance(pageSelection);
          if (/[а-яё]/i.test(pageSelection)) utt.lang = "ru-RU";
          window.speechSynthesis.speak(utt);
        },
      });

      actions.push({
        id: "sel-quote-note",
        label: "Save Quote as Vault Note",
        icon: "src-note",
        separatorBefore: true,
        run: async () => {
          const activeTitle = workspaceStore.activeTab?.title ?? "ARK Selection";
          const slug = `clips/quote-${Date.now().toString(36)}`;
          const noteTitle = `Quote — ${activeTitle.slice(0, 42)}`;
          const body = `# ${noteTitle}\n\n> ${pageSelection.replace(/\n/g, "\n> ")}\n\nCaptured from [[${activeTitle}]].\n`;
          try {
            const saved = await invoke<SavedNoteSummary>("save_vault_note", {
              noteRelPath: slug,
              title: noteTitle,
              markdownBody: body,
            });
            await onRefreshEngine();
            showQuickToast(`Saved quote to Vault (${saved.entry_path})`);
          } catch (err) {
            showQuickToast(`Could not save quote: ${String(err)}`);
          }
        },
      });

      actions.push({
        id: "sel-flashcard",
        label: "Turn Selection into Flashcard",
        icon: "act-card-create",
        run: async () => {
          const srcTitle = workspaceStore.activeTab?.title ?? "Captured Selection";
          const prompt = `Key insight from "${srcTitle}":`;
          try {
            await invoke("create_flashcard", {
              deckName: "Captured Quotes",
              frontPrompt: prompt,
              backAnswer: pageSelection.slice(0, 600),
              sourcePackageId: workspaceStore.activeTab?.packageId ?? null,
              sourceEntryPath: workspaceStore.activeTab?.entryPath ?? null,
              sourceQuote: pageSelection.slice(0, 300),
            });
            await onRefreshEngine();
            showQuickToast("Added FSRS flashcard to 'Captured Quotes'");
          } catch (err) {
            showQuickToast(`Could not create card: ${String(err)}`);
          }
        },
      });

      return { title, actions };
    }

    // 3. Clicked on a Tab Pill
    const tabPill = target?.closest("[data-ark-tab-id]") as HTMLElement | null;
    if (tabPill) {
      const leafId = tabPill.getAttribute("data-ark-leaf-id") ?? "";
      const tabId = tabPill.getAttribute("data-ark-tab-id") ?? "";
      const leaf = collectLeaves(workspaceStore.currentDesktop.root).find(
        (l) => l.id === leafId,
      );
      const tab = leaf?.tabs.find((t) => t.id === tabId);
      if (leaf && tab) {
        title = `Tab · ${tab.title}`;
        actions.push({
          id: "tab-focus",
          label: "Switch to This Tab",
          icon: tab.icon,
          run: () => {
            leaf.activeTabId = tab.id;
            workspaceStore.focusLeaf(leaf.id);
            workspaceStore.saveSession();
          },
        });
        actions.push({
          id: "tab-dup",
          label: "Duplicate Tab",
          icon: "ui-plus",
          run: () => workspaceStore.duplicateTab(leaf.id, tab.id),
        });
        if (!isMobile) {
          actions.push({
            id: "tab-split-r",
            label: "Move to Split Pane Right",
            icon: "ui-sidebar",
            separatorBefore: true,
            run: () => workspaceStore.dropTabOnTarget(leaf.id, tab.id, leaf.id, "right"),
          });
          actions.push({
            id: "tab-split-d",
            label: "Move to Split Pane Down",
            icon: "ui-sidebar",
            run: () => workspaceStore.dropTabOnTarget(leaf.id, tab.id, leaf.id, "bottom"),
          });
          actions.push({
            id: "tab-float",
            label: "Detach as Floating Window",
            icon: "ui-external-link",
            run: () => workspaceStore.popOutTabToFloating(leaf.id, tab.id),
          });
        }
        if (leaf.tabs.length > 1) {
          actions.push({
            id: "tab-close-others",
            label: "Close Other Tabs in Pane",
            icon: "ui-minus",
            separatorBefore: true,
            run: () => workspaceStore.closeOtherTabs(leaf.id, tab.id),
          });
        }
        actions.push({
          id: "tab-close",
          label: "Close Tab",
          icon: "ui-close",
          shortcut: sc.closeTab,
          danger: true,
          separatorBefore: leaf.tabs.length <= 1,
          run: () => workspaceStore.closeTab(leaf.id, tab.id),
        });
        return { title, actions };
      }
    }

    // 4. Clicked on an annotated ARK item (Document entry, Vault note, or Mounted Source)
    const ctxEl = target?.closest("[data-ark-ctx-kind]") as HTMLElement | null;
    if (ctxEl) {
      const kind = ctxEl.getAttribute("data-ark-ctx-kind");
      const pkgId = ctxEl.getAttribute("data-ark-pkg") ?? "";
      const entryPath = ctxEl.getAttribute("data-ark-entry") ?? "";
      const itemTitle = ctxEl.getAttribute("data-ark-title") ?? (entryPath || pkgId);

      if (kind === "doc" && pkgId && entryPath) {
        title = itemTitle;
        actions.push({
          id: "doc-open",
          label: "Open Article",
          icon: "src-book",
          run: () => workspaceStore.openDocument(pkgId, entryPath, itemTitle, "current"),
        });
        actions.push({
          id: "doc-open-tab",
          label: "Open in New Tab",
          icon: "ui-plus",
          run: () => workspaceStore.openDocument(pkgId, entryPath, itemTitle, "tab"),
        });
        if (!isMobile) {
          actions.push({
            id: "doc-open-split",
            label: "Open Side-by-Side (Split)",
            icon: "ui-sidebar",
            run: () => workspaceStore.openDocument(pkgId, entryPath, itemTitle, "split"),
          });
          actions.push({
            id: "doc-open-float",
            label: "Open in Floating Window",
            icon: "ui-external-link",
            run: () => workspaceStore.openDocument(pkgId, entryPath, itemTitle, "float"),
          });
        }
        actions.push({
          id: "doc-bookmark",
          label: "Bookmark Document",
          icon: "act-bookmark",
          separatorBefore: true,
          run: async () => {
            try {
              await invoke("add_document_annotation", {
                packageId: pkgId,
                entryPath,
                kind: "bookmark",
                selectedQuote: itemTitle,
                noteBody: null,
              });
              showQuickToast(`Bookmarked "${itemTitle}"`);
            } catch (err) {
              showQuickToast(String(err));
            }
          },
        });
        actions.push({
          id: "doc-graph",
          label: "Explore in Knowledge Graph",
          icon: "act-graph-jump",
          run: () =>
            workspaceStore.openView("library", {
              subTab: "graph",
              initialQuery: itemTitle,
              inSplit: isMobile ? undefined : "row",
            }),
        });
        actions.push({
          id: "doc-copy-ref",
          label: "Copy Document Title",
          icon: "ui-copy",
          run: async () => {
            await navigator.clipboard.writeText(itemTitle).catch(() => {});
            showQuickToast("Copied title");
          },
        });
        return { title, actions };
      }

      if (kind === "note" && entryPath) {
        title = `Note · ${itemTitle}`;
        actions.push({
          id: "note-edit",
          label: "Open in Note Editor",
          icon: "ui-edit",
          run: () => workspaceStore.openView("vault", { notePath: entryPath }),
        });
        actions.push({
          id: "note-read",
          label: isMobile ? "Open in Reader" : "Open Reader Side-by-Side",
          icon: "src-book",
          run: () =>
            workspaceStore.openDocument(
              "ark:pkg:user.vault",
              entryPath,
              itemTitle,
              isMobile ? "current" : "split",
            ),
        });
        actions.push({
          id: "note-graph",
          label: "Show Connections in Graph",
          icon: "act-graph-jump",
          run: () =>
            workspaceStore.openView("library", {
              subTab: "graph",
              initialQuery: itemTitle,
            }),
        });
        actions.push({
          id: "note-copy-wiki",
          label: `Copy [[${itemTitle.slice(0, 22)}]] Link`,
          icon: "ui-copy",
          separatorBefore: true,
          run: async () => {
            await navigator.clipboard.writeText(`[[${itemTitle}]]`).catch(() => {});
            showQuickToast(`Copied [[${itemTitle}]]`);
          },
        });
        actions.push({
          id: "note-trash",
          label: "Move Note to Trash",
          icon: "ui-trash",
          danger: true,
          separatorBefore: true,
          run: async () => {
            try {
              await invoke("delete_vault_note", { entryPath });
              await onRefreshEngine();
              showQuickToast(`Moved "${itemTitle}" to Trash`);
            } catch (err) {
              showQuickToast(String(err));
            }
          },
        });
        return { title, actions };
      }

      if (kind === "source" && pkgId) {
        title = `Source · ${itemTitle}`;
        actions.push({
          id: "src-reindex",
          label: "Re-Index Source for Full-Text Search",
          icon: "ui-refresh",
          run: async () => {
            showQuickToast(`Indexing "${itemTitle}"…`);
            try {
              await invoke("index_mounted_package", { packageId: pkgId });
              await onRefreshEngine();
              showQuickToast(`Indexed "${itemTitle}"`);
            } catch (err) {
              showQuickToast(String(err));
            }
          },
        });
        actions.push({
          id: "src-copy-id",
          label: "Copy Source Package ID",
          icon: "ui-copy",
          run: async () => {
            await navigator.clipboard.writeText(pkgId).catch(() => {});
            showQuickToast(`Copied ${pkgId}`);
          },
        });
        return { title, actions };
      }
    }

    // 5. Clicked on a Link inside Reader or Markdown preview
    const anchor = target?.closest("a") as HTMLAnchorElement | null;
    if (anchor) {
      const linkLabel = (anchor.textContent ?? "").trim() || "Document Link";
      const targetVal =
        anchor.getAttribute("data-ark-wiki") ??
        anchor.getAttribute("data-ark-entry") ??
        anchor.getAttribute("data-ark-href") ??
        anchor.getAttribute("href") ??
        "";
      title = `Link · ${linkLabel.slice(0, 32)}`;
      actions.push({
        id: "lnk-open",
        label: "Follow Link",
        icon: "src-book",
        run: () => anchor.click(),
      });
      if (!isMobile) {
        actions.push({
          id: "lnk-split",
          label: "Open Link in Split Pane",
          icon: "ui-sidebar",
          run: () => {
            anchor.dispatchEvent(
              new MouseEvent("click", { bubbles: true, cancelable: true, shiftKey: true }),
            );
          },
        });
      }
      if (targetVal) {
        actions.push({
          id: "lnk-copy",
          label: "Copy Link Target",
          icon: "ui-copy",
          run: async () => {
            await navigator.clipboard.writeText(targetVal).catch(() => {});
            showQuickToast("Copied link target");
          },
        });
      }
      return { title, actions };
    }

    // 6. General Workspace Context Menu (anywhere else in ARK)
    const activeTab = workspaceStore.activeTab;
    title = activeTab ? `ARK · ${activeTab.title}` : "ARK Workspace";

    if (activeTab?.kind === "reader" && activeTab.history.length > 1) {
      if (activeTab.historyIndex > 0) {
        actions.push({
          id: "nav-back",
          label: "Back to Previous Article",
          icon: "ui-chevron-left",
          run: () => workspaceStore.navigateHistory(-1),
        });
      }
      if (activeTab.historyIndex < activeTab.history.length - 1) {
        actions.push({
          id: "nav-fwd",
          label: "Forward Article",
          icon: "ui-chevron-right",
          run: () => workspaceStore.navigateHistory(1),
        });
      }
    }

    actions.push({
      id: "ws-omnibar",
      label: "Search & Commands",
      icon: "act-search",
      shortcut: isMobile ? undefined : sc.omnibar,
      separatorBefore: actions.length > 0,
      run: () => onOpenOmnibar(),
    });

    if (onOpenQuickCapture) {
      actions.push({
        id: "ws-quick-capture",
        label: "Quick Capture Thought",
        icon: "ui-plus",
        shortcut: isMobile ? undefined : sc.quickCapture,
        run: () => onOpenQuickCapture(),
      });
    }

    actions.push({
      id: "ws-new-note",
      label: "Write New Vault Note",
      icon: "nav-vault",
      shortcut: isMobile ? undefined : sc.newNote,
      run: () => workspaceStore.openView("vault"),
    });

    actions.push({
      id: "ws-library",
      label: "Open Library & Knowledge Graph",
      icon: "nav-library",
      run: () => workspaceStore.openView("library"),
    });

    if (!isMobile) {
      actions.push({
        id: "ws-split-r",
        label: "Split Active Pane Right",
        icon: "ui-sidebar",
        shortcut: sc.splitRight,
        separatorBefore: true,
        run: () => workspaceStore.splitLeaf(workspaceStore.activeLeaf.id, "row"),
      });
      actions.push({
        id: "ws-zen",
        label: workspaceStore.zenMode ? "Exit Zen Focus Mode" : "Enter Zen Focus Mode",
        icon: "ui-fullscreen",
        shortcut: sc.zenMode,
        run: () => {
          workspaceStore.zenMode = !workspaceStore.zenMode;
        },
      });
    }

    actions.push({
      id: "ws-theme",
      label: themeStore.activePalette.isDark
        ? "Switch to Light Paper Theme"
        : "Switch to Dark Graphite Theme",
      icon: themeStore.activePalette.isDark ? "ui-theme-light" : "ui-theme-dark",
      shortcut: isMobile ? undefined : sc.toggleTheme,
      separatorBefore: isMobile,
      run: () => themeStore.toggleLightDark(),
    });

    actions.push({
      id: "ws-settings",
      label: "Settings & Shortcuts",
      icon: "nav-settings",
      shortcut: isMobile ? undefined : sc.settings,
      run: () => workspaceStore.openView("settings"),
    });

    if (!isMobile) {
      actions.push({
        id: "ws-tray",
        label: "Hide Window to System Tray",
        icon: "ui-minus",
        separatorBefore: true,
        run: async () => {
          await invoke("hide_to_system_tray").catch(() => {});
        },
      });
    }

    return { title, actions };
  }

  function openMenuAt(clientX: number, clientY: number, target: HTMLElement | null) {
    const built = buildContextItems(target);
    if (built.actions.length === 0) return;
    headerTitle = built.title;
    items = built.actions;
    rawX = clientX;
    rawY = clientY;
    clampedX = clientX;
    clampedY = clientY;
    focusIdx = -1;
    visible = true;
  }

  $effect(() => {
    if (!visible || !menuEl || themeStore.isMobile) return;
    const rect = menuEl.getBoundingClientRect();
    const pad = 10;
    const maxX = Math.max(pad, window.innerWidth - rect.width - pad);
    const maxY = Math.max(pad, window.innerHeight - rect.height - pad);
    clampedX = Math.min(Math.max(pad, rawX), maxX);
    clampedY = Math.min(Math.max(pad, rawY), maxY);
  });

  async function executeItem(item: MenuActionItem) {
    if (item.disabled) return;
    closeMenu();
    await item.run();
  }

  onMount(() => {
    const onContextMenu = (e: MouseEvent) => {
      if (!themeStore.config.customContextMenu) return;
      // In dev builds, Shift+Right-Click allows native WebView DevTools Inspect Element
      if (import.meta.env.DEV && e.shiftKey) return;
      e.preventDefault();
      openMenuAt(e.clientX, e.clientY, e.target as HTMLElement | null);
    };

    const onPointerDownClose = (e: PointerEvent) => {
      if (!visible) return;
      if (menuEl && menuEl.contains(e.target as Node)) return;
      closeMenu();
    };

    const onKeyDown = (e: KeyboardEvent) => {
      if (!visible) return;
      if (e.key === "Escape") {
        e.preventDefault();
        closeMenu();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        focusIdx = (focusIdx + 1) % Math.max(1, items.length);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        focusIdx = (focusIdx - 1 + items.length) % Math.max(1, items.length);
      } else if (e.key === "Enter" && focusIdx >= 0 && items[focusIdx]) {
        e.preventDefault();
        void executeItem(items[focusIdx]);
      }
    };

    // Mobile & Touchscreen Long-Press (~460ms)
    let touchTimer: ReturnType<typeof setTimeout> | null = null;
    let touchStartX = 0;
    let touchStartY = 0;

    const clearTouchTimer = () => {
      if (touchTimer) {
        clearTimeout(touchTimer);
        touchTimer = null;
      }
    };

    const onTouchPointerDown = (e: PointerEvent) => {
      if (e.pointerType !== "touch" || !themeStore.config.customContextMenu) return;
      const target = e.target as HTMLElement | null;
      if (!target) return;
      if (
        menuEl?.contains(target) ||
        target.closest('canvas, input[type="range"], .splitter, .sidebar-resizer')
      ) {
        return;
      }
      clearTouchTimer();
      touchStartX = e.clientX;
      touchStartY = e.clientY;
      touchTimer = setTimeout(() => {
        touchTimer = null;
        try {
          navigator.vibrate?.(12);
        } catch {}
        openMenuAt(touchStartX, touchStartY, target);
      }, 460);
    };

    const onTouchPointerMove = (e: PointerEvent) => {
      if (!touchTimer || e.pointerType !== "touch") return;
      if (Math.hypot(e.clientX - touchStartX, e.clientY - touchStartY) > 10) {
        clearTouchTimer();
      }
    };

    const onWindowBlurOrResize = () => {
      clearTouchTimer();
      if (visible) closeMenu();
    };

    window.addEventListener("contextmenu", onContextMenu);
    window.addEventListener("pointerdown", onPointerDownClose, true);
    window.addEventListener("pointerdown", onTouchPointerDown, { passive: true });
    window.addEventListener("pointermove", onTouchPointerMove, { passive: true });
    window.addEventListener("pointerup", clearTouchTimer, { passive: true });
    window.addEventListener("pointercancel", clearTouchTimer, { passive: true });
    window.addEventListener("scroll", clearTouchTimer, true);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("blur", onWindowBlurOrResize);
    window.addEventListener("resize", onWindowBlurOrResize);

    return () => {
      clearTouchTimer();
      if (toastTimer) clearTimeout(toastTimer);
      window.removeEventListener("contextmenu", onContextMenu);
      window.removeEventListener("pointerdown", onPointerDownClose, true);
      window.removeEventListener("pointerdown", onTouchPointerDown);
      window.removeEventListener("pointermove", onTouchPointerMove);
      window.removeEventListener("pointerup", clearTouchTimer);
      window.removeEventListener("pointercancel", clearTouchTimer);
      window.removeEventListener("scroll", clearTouchTimer, true);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("blur", onWindowBlurOrResize);
      window.removeEventListener("resize", onWindowBlurOrResize);
    };
  });
</script>

{#if visible}
  {#if themeStore.isMobile}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="ctx-backdrop" onclick={closeMenu}></div>
  {/if}

  <div
    bind:this={menuEl}
    role="menu"
    tabindex="-1"
    aria-label={headerTitle}
    class={["ark-ctx-menu", themeStore.isMobile && "mobile-sheet"]}
    style={themeStore.isMobile ? "" : `left: ${clampedX}px; top: ${clampedY}px;`}
  >
    {#if themeStore.isMobile}
      <div class="sheet-grabber"></div>
    {/if}

    <div class="ctx-header">
      <span>{headerTitle}</span>
      {#if themeStore.isMobile}
        <button type="button" class="sheet-close" onclick={closeMenu} aria-label="Close menu">
          <ArkIcon name="ui-close" size={14} motionTier="off" />
        </button>
      {/if}
    </div>

    <div class="ctx-items">
      {#each items as item, idx (item.id)}
        {#if item.separatorBefore && idx > 0}
          <div class="ctx-sep" role="separator"></div>
        {/if}
        <button
          type="button"
          role="menuitem"
          disabled={item.disabled}
          class={[
            "ctx-row",
            item.danger && "danger",
            focusIdx === idx && "focused",
          ]}
          onclick={() => void executeItem(item)}
        >
          <ArkIcon name={item.icon} size={themeStore.isMobile ? 17 : 14} {motionTier} />
          <span class="ctx-lbl">{item.label}</span>
          {#if item.shortcut}
            <kbd class="ctx-kbd ark-mono">{item.shortcut}</kbd>
          {/if}
        </button>
      {/each}
    </div>
  </div>
{/if}

{#if toastMsg}
  <div class={["ctx-toast", themeStore.isMobile && "mobile-toast"]}>
    {toastMsg}
  </div>
{/if}

<style>
  .ctx-backdrop {
    position: fixed;
    inset: 0;
    z-index: 9500;
    background: rgba(0, 0, 0, 0.38);
    backdrop-filter: blur(2px);
  }
  .ark-ctx-menu {
    position: fixed;
    z-index: 9600;
    min-width: 224px;
    max-width: 300px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius);
    padding: 5px;
    box-shadow: 0 18px 48px rgba(0, 0, 0, 0.32);
    user-select: none;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .ark-ctx-menu.mobile-sheet {
    left: 8px;
    right: 8px;
    bottom: 8px;
    top: auto;
    min-width: 0;
    max-width: none;
    max-height: 78vh;
    padding: 8px 10px 12px;
    border-radius: calc(var(--ark-radius) + 6px);
    box-shadow: 0 -12px 44px rgba(0, 0, 0, 0.36);
  }
  .sheet-grabber {
    width: 38px;
    height: 4px;
    border-radius: 99px;
    background: var(--ark-line-strong);
    margin: 0 auto 4px;
  }
  .ctx-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 5px 9px 6px;
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.04em;
    color: var(--ark-ink-muted);
    border-bottom: 1px solid var(--ark-line);
    margin-bottom: 2px;
  }
  .ctx-header span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sheet-close {
    padding: 4px;
    color: var(--ark-ink-muted);
  }
  .ctx-items {
    display: flex;
    flex-direction: column;
    gap: 1px;
    overflow-y: auto;
  }
  .ctx-sep {
    height: 1px;
    background: var(--ark-line);
    margin: 4px 6px;
  }
  .ctx-row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 6px 9px;
    border-radius: calc(var(--ark-radius-sm) - 1px);
    font-size: 12.5px;
    text-align: left;
    color: var(--ark-ink);
  }
  .mobile-sheet .ctx-row {
    padding: 11px 12px;
    font-size: 14px;
    gap: 11px;
  }
  .ctx-row:hover:not(:disabled),
  .ctx-row.focused:not(:disabled) {
    background: color-mix(in srgb, var(--ark-accent) 13%, var(--ark-bg-elev));
  }
  .ctx-row.danger {
    color: var(--ark-danger);
  }
  .ctx-row.danger:hover:not(:disabled) {
    background: color-mix(in srgb, var(--ark-danger) 14%, var(--ark-bg-elev));
  }
  .ctx-lbl {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ctx-kbd {
    font-size: 10.5px;
    padding: 1px 5px;
    border-radius: 4px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    color: var(--ark-ink-muted);
  }
  .ctx-toast {
    position: fixed;
    bottom: 18px;
    right: 18px;
    z-index: 9700;
    padding: 8px 14px;
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-radius: var(--ark-radius-sm);
    font-size: 12.5px;
    font-weight: 600;
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.28);
    pointer-events: none;
  }
  .ctx-toast.mobile-toast {
    left: 16px;
    right: 16px;
    bottom: 72px;
    text-align: center;
  }
</style>

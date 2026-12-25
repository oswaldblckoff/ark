export type WorkspaceMode = "library" | "atlas" | "vault_learn" | "toolbox";
export type ResourceMode = "eco" | "balanced" | "performance" | "custom";
export type SearchMode = "exact" | "lexical" | "hybrid";
export type MotionTier = "off" | "essential" | "full_tactile";

export type OptionalModuleId =
  | "full_text_search"
  | "knowledge_graph"
  | "offline_maps"
  | "personal_vault"
  | "learn_flashcards"
  | "offline_toolbox";

export interface BudgetMeter {
  used_bytes: number;
  limit_bytes: number;
  utilization_permille: number;
  within_budget: boolean;
}

export interface BudgetReport {
  storage: BudgetMeter;
  staging: BudgetMeter;
  ram: BudgetMeter;
  background_jobs_allowed: boolean;
}

export interface EngineSnapshot {
  engine_version: string;
  active_mode: WorkspaceMode;
  resource_mode: ResourceMode;
  form_factor: "desktop" | "phone" | "tablet" | "embedded";
  motion_tier: MotionTier;
  porter_lan_active: boolean;
  installed_package_count: number;
  mounted_reader_count: number;
  mounted_map_count: number;
  indexed_package_count: number;
  catalog_document_count: number;
  graph_node_count: number;
  graph_edge_count: number;
  flashcard_total_count: number;
  flashcard_due_count: number;
  mirror_catalog_count: number;
  vault_enabled: boolean;
  micro_format_version: number;
  budget_report: BudgetReport;
}

export interface HardwareTelemetry {
  total_ram_bytes: number;
  available_ram_bytes: number;
  total_disk_bytes: number;
  free_disk_bytes: number;
  logical_cpu_cores: number;
}

export interface InstalledPackageRecord {
  id: string;
  display_name: string;
  version: string;
  format: string;
  archive_bytes: number;
  index_bytes: number;
  license_spdx: string;
}

export interface MirrorEndpoint {
  url: string;
  priority: number;
  region: string;
}

export interface OverlayPackageManifest {
  package_id: string;
  name: string;
  version: string;
  description: string;
  category: string;
  languages: string[];
  format: string;
  file_name: string;
  publisher: string;
  license_spdx: string;
  download_bytes: number;
  installed_bytes: number;
  estimated_index_bytes: number;
  mirrors: MirrorEndpoint[];
}

export interface InstallationPlan {
  total_download_bytes: number;
  projected_persistent_bytes: number;
  peak_staging_bytes: number;
  estimated_peak_ram_bytes: number;
  budget_report: BudgetReport;
  can_proceed: boolean;
  warnings: string[];
}

export interface DocumentOutlineHeading {
  level: number;
  text: string;
  anchor: string | null;
}

export interface NormalizedDocument {
  document_id: string;
  package_id: string;
  title: string;
  entry_path: string;
  safe_html: string;
  headings: DocumentOutlineHeading[];
  outgoing_links: { target: string; label: string }[];
  provenance: {
    format: "zim" | "markdown" | "epub" | "pdf" | "pmtiles";
    source_title: string;
    license: string | null;
  };
}

export interface EntrySummary {
  entry_path: string;
  title: string;
  mime_type: string;
  is_redirect: boolean;
}

export interface FusedSearchResult {
  document_id: string;
  package_id: string;
  entry_path: string;
  title: string;
  snippet: string;
  language: string;
  rrf_score: number;
  match_signals: string[];
}

export interface SavedNoteSummary {
  entry_path: string;
  title: string;
  kind: string;
  source_url: string | null;
  updated_unix: number;
  outgoing_link_count: number;
}

export interface BacklinkRecord {
  source_entry_path: string;
  source_title: string;
  link_label: string;
}

export interface AnnotationRecord {
  annotation_id: number;
  package_id: string;
  entry_path: string;
  kind: "highlight" | "bookmark" | "note";
  selected_quote: string | null;
  note_body: string | null;
  created_unix: number;
}

export interface FlashcardRecord {
  card_id: number;
  deck_name: string;
  front_prompt: string;
  back_answer: string;
  source_package_id: string | null;
  source_entry_path: string | null;
  source_quote: string | null;
  memory: {
    stability_days: number;
    difficulty: number;
    reps: number;
    lapses: number;
    due_unix: number;
  };
}

export interface PathStep {
  from_title: string;
  to_title: string;
  relation: string;
  origin: "explicit" | "auto_inferred";
  confidence_permille: number;
  explanation: string;
}

export type ViewKind =
  | "bridge"
  | "library"
  | "reader"
  | "atlas"
  | "vault"
  | "learn"
  | "toolbox"
  | "packages"
  | "porter"
  | "console"
  | "settings";

export interface DocHistoryEntry {
  packageId: string;
  entryPath: string;
  title?: string;
}

export interface TileTab {
  id: string;
  kind: ViewKind;
  title: string;
  icon: string;
  packageId?: string;
  entryPath?: string;
  notePath?: string;
  initialQuery?: string;
  history: DocHistoryEntry[];
  historyIndex: number;
}

export interface TileLeaf {
  type: "leaf";
  id: string;
  tabs: TileTab[];
  activeTabId: string;
}

export interface TileSplit {
  type: "split";
  id: string;
  direction: "row" | "col";
  ratio: number;
  first: TileNode;
  second: TileNode;
}

export type TileNode = TileLeaf | TileSplit;

export interface WorkspaceDesktop {
  index: number;
  label: string;
  root: TileNode;
  activeLeafId: string;
  zoomedLeafId: string | null;
}

export type UiProfile = "everyday" | "operator";
export type DockPosition = "left" | "top" | "bottom" | "hidden";
export type ReaderFontFamily = "sans" | "serif" | "mono";

export interface ThemePalette {
  id: string;
  name: string;
  isDark: boolean;
  bg: string;
  bgElev: string;
  bgCard: string;
  ink: string;
  inkMuted: string;
  line: string;
  lineStrong: string;
  accent: string;
  accentFg: string;
  ok: string;
  warn: string;
  danger: string;
}

export interface UiCustomization {
  profile: UiProfile;
  themeId: string;
  customPalette: ThemePalette | null;
  dockPosition: DockPosition;
  nativeWindowFrame: boolean;
  radiusPx: number;
  tileGapPx: number;
  activeBorderPx: number;
  readerFont: ReaderFontFamily;
  readerFontSizePx: number;
  readerMaxWidthCh: number;
  autoRestoreSession: boolean;
  showSplashOnBoot: boolean;
  topBar: {
    workspaces: boolean;
    telemetry: boolean;
    networkStatus: boolean;
    splitControls: boolean;
  };
}

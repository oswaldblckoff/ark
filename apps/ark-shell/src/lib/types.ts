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

export interface VersionContractsReport {
  workspace_schema_version: number;
  vault_sqlite_schema_version: number;
  learn_sqlite_schema_version: number;
  porter_bundle_schema_version: number;
  catalog_feed_schema_version: number;
  overlay_manifest_schema_version: number;
  micro_format_version: number;
}

export interface EngineSnapshot {
  engine_version: string;
  git_commit?: string;
  build_channel?: string;
  workspace_schema_version?: number;
  contracts?: VersionContractsReport;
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
  data_root_path?: string | null;
  budget_report: BudgetReport;
}

export interface WorkspaceStorageInfo {
  current_data_dir: string;
  default_data_dir: string;
  is_custom: boolean;
  storage_mode?: string;
  pointer_file_path: string;
  free_disk_bytes: number;
}

export interface ReleaseInstallerAsset {
  name: string;
  size_bytes: number;
  download_url: string;
  platform: string;
}

export interface ReleaseUpdateCheckReport {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string;
  release_title: string;
  release_notes: string;
  published_at: string | null;
  assets: ReleaseInstallerAsset[];
  status_message: string;
}

export interface DownloadProgressEvent {
  package_id: string;
  stage: "downloading" | "verifying" | "activating" | "indexing" | "done" | "cancelled";
  received_bytes: number;
  total_bytes: number;
  percent: number;
  speed_bytes_per_sec: number;
  eta_seconds: number | null;
  mirror_url: string | null;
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
  region?: string | null;
}

export interface OverlayPackageManifest {
  schema_version?: number;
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
  estimated_ram_bytes?: number;
  sha256_hex?: string;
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
  anchor: string;
}

export interface ExtractedDocLink {
  target: string;
  label: string;
  kind: "internal_entry" | "wiki_concept" | "external_url";
}

export interface NormalizedDocument {
  document_id: string;
  package_id: string;
  title: string;
  entry_path: string;
  safe_html: string;
  outline: DocumentOutlineHeading[];
  links: ExtractedDocLink[];
  tags?: string[];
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

export interface RandomArticleHit {
  package_id: string;
  entry_path: string;
  title: string;
  source_title: string;
}

export interface SavedNoteSummary {
  entry_path: string;
  title: string;
  kind: string;
  source_url: string | null;
  updated_unix: number;
  outgoing_link_count: number;
  tags?: string[];
}

export interface ReadingProgressRecord {
  package_id: string;
  entry_path: string;
  title: string;
  scroll_ratio: number;
  heading_anchor: string | null;
  updated_unix: number;
}

export interface IndexProgress {
  package_id: string;
  state: "building" | "paused" | "ready" | "failed";
  indexed_doc_count: number;
  next_resume_offset: number;
  total_entries: number;
}

export interface DecodedMapViewport {
  tile_zoom: number;
  tiles_decoded: number;
  polygons: { kind: string; rings: [number, number][][] }[];
  lines: { kind: string; points: [number, number][] }[];
  labels: { name: string; kind: string; lon: number; lat: number }[];
}

export interface TrashedNoteSummary {
  trash_id: string;
  original_entry_path: string;
  title: string;
  kind: string;
  source_url: string | null;
  trashed_unix: number;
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
  kind: "highlight" | "bookmark" | "margin_note";
  selected_quote: string | null;
  note_body: string | null;
  created_unix: number;
}

export interface QuizQuestion {
  prompt: string;
  options: string[];
  correct_index: number;
  explanation: string;
}

export interface CourseLesson {
  lesson_id: string;
  title: string;
  summary_markdown: string;
  linked_package_id: string | null;
  linked_entry_path: string | null;
  quiz: QuizQuestion[];
}

export interface OfflineCourseManifest {
  course_id: string;
  title: string;
  category: string;
  passing_score_pct: number;
  lessons: CourseLesson[];
}

export interface CourseProgressSummary {
  course_id: string;
  title: string;
  category: string;
  completed_lessons: number;
  total_lessons: number;
  completion_pct: number;
}

export interface LessonProgressEntry {
  lesson_id: string;
  best_score_pct: number;
  completed: boolean;
}

export interface CourseDetailView {
  manifest: OfflineCourseManifest;
  lesson_progress: LessonProgressEntry[];
}

export interface QuizGradeReport {
  course_id: string;
  lesson_id: string;
  correct_count: number;
  total_questions: number;
  score_pct: number;
  passed: boolean;
  explanations: string[];
}

export interface MapBounds {
  min_lon: number;
  min_lat: number;
  max_lon: number;
  max_lat: number;
  center_lon: number;
  center_lat: number;
  center_zoom: number;
}

export interface PmTilesHeaderInfo {
  map_id: string;
  tile_type: "mvt" | "png" | "jpeg" | "webp" | "avif" | "unknown";
  min_zoom: number;
  max_zoom: number;
  addressed_tiles_count: number;
  archive_bytes: number;
  bounds: MapBounds;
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
  from_label: string;
  to_label: string;
  edge: {
    relation: string;
    origin: string;
    status: "candidate" | "accepted" | "rejected";
    confidence: number | null;
    explanation: string;
  };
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

export type MiniToolId = "player" | "timer" | "calc" | "units" | "cyber" | "ref" | "radix";

export type PlayerSkinId = "minimal" | "vinyl" | "terminal";

export interface AudioFolderInfo {
  path: string;
  label: string;
  is_internal: boolean;
  track_count: number;
}

export interface AudioTrackInfo {
  id: string;
  title: string;
  artist: string;
  album: string;
  folder_path: string;
  folder_label: string;
  is_internal: boolean;
  ext: string;
  size_bytes: number;
  has_cover: boolean;
  stream_url: string;
  cover_url: string | null;
}

export interface AudioLibrarySnapshot {
  internal_media_dir: string;
  folders: AudioFolderInfo[];
  tracks: AudioTrackInfo[];
}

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
  subTab?: "documents" | "graph";
  miniTool?: MiniToolId;
  history: DocHistoryEntry[];
  historyIndex: number;
}

export interface FloatingWindow {
  id: string;
  tab: TileTab;
  x: number;
  y: number;
  width: number;
  height: number;
  zIndex: number;
  pinned?: boolean;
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
  floating: FloatingWindow[];
}

export type UiProfile = "everyday" | "operator";
export type DockPosition = "left" | "top" | "bottom" | "hidden";
export type ReaderFontFamily = "sans" | "serif" | "mono";
export type LayoutFormMode = "auto" | "desktop" | "mobile";

export type ShortcutActionId =
  | "omnibar"
  | "quickCapture"
  | "newNote"
  | "settings"
  | "toggleTheme"
  | "zenMode"
  | "splitRight"
  | "splitDown"
  | "zoomTile"
  | "closeTab";

export type ShortcutBindings = Record<ShortcutActionId, string>;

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
  layoutMode: LayoutFormMode;
  nativeWindowFrame: boolean;
  closeToTray: boolean;
  startMinimizedToTray: boolean;
  customContextMenu: boolean;
  confirmBeforeTrash: boolean;
  defaultSearchScope: "all" | "selected";
  radiusPx: number;
  tileGapPx: number;
  activeBorderPx: number;
  readerFont: ReaderFontFamily;
  readerFontSizePx: number;
  readerMaxWidthCh: number;
  autoRestoreSession: boolean;
  showSplashOnBoot: boolean;
  shortcuts: ShortcutBindings;
  topBar: {
    workspaces: boolean;
    telemetry: boolean;
    networkStatus: boolean;
    splitControls: boolean;
  };
}

export interface WorkspaceDiskBreakdown {
  packages_bytes: number;
  indexes_bytes: number;
  staging_bytes: number;
  staging_file_count: number;
  vault_bytes: number;
  catalogs_bytes: number;
  total_bytes: number;
  in_cloud_sync_folder: boolean;
}

export interface StorageCleanupResult {
  freed_bytes: number;
  removed_count: number;
}

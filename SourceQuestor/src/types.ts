export type Theme = 'light' | 'dark' | 'system';
export interface Settings {
  proxy_url: string;
  theme: Theme;
  shell: string;
  timeout_seconds: number;
  retention_days: number;
  token_present: boolean;
  default_working_directory: string;
  color_theme: string;
  language: string;
}
export interface BrowserSnapshot { title: string; url: string; text: string; truncated: boolean }
export interface ChatAttachment { name: string; text: string; truncated: boolean; source?: 'browser' }
export type ChatProvider = 'claude' | 'openrouter' | 'openai' | 'claude_code' | 'codex';
export interface ProviderFallback { enabled: boolean; first: 'openrouter' | 'openai' }
export interface OpenRouterSettings { model: string; token_present: boolean }
export interface McpServer { id: string; name: string; transport: 'http' | 'stdio'; target: string; args: string[]; token_present: boolean }
export interface McpTool { name: string; description?: string; inputSchema?: Record<string, unknown> }
export interface McpStatus { running: boolean; transport: 'stdio'; command: string; args: string[]; pipe: string | null; discovery_path: string; version: string; error: string | null; tools: McpTool[]; config: Record<string, unknown> }
export interface McpResult { content?: Array<{ text?: string }>; structuredContent?: unknown; isError?: boolean }
export interface ConversationFolder { id: string; name: string; collapsed: boolean; }
export interface Conversation {
  folder_id?: string | null;
  sort_order?: number;
  provider?: ChatProvider;
  id: string;
  title: string;
  updated_at: string;
  pinned: boolean;
  archived: boolean;
  working_directory: string;
  mode: string;
}
export interface Prompt { id: string; title: string; content: string }
export interface SshProfile {
  id: string | null;
  name: string;
  group: string;
  target: string;
  password: boolean;
  password_present?: boolean;
  username: string;
  port: number | null;
  host_key: string;
  /** Pełna ścieżka do klucza prywatnego OpenSSH (ssh -i); pusta = hasło albo konfiguracja OpenSSH. */
  identity_file?: string;
}
export interface ProjectMemoryEntry {
  id: string;
  /** Dziś wyłącznie `ssh`; notatki projektu są w pamięci długoterminowej (`MemoryEntry`). */
  kind: 'ssh';
  title: string;
  verified_at: string | null;
}
export interface ToolAction {
  ssh_alias?: string | null;
  type?: 'powershell' | 'ssh_session' | 'browser_click' | 'app_config' | 'diagnostics' | 'claude_code_tool' | 'codex_tool' | 'delegate' | 'debate_read';
  /** Karta ssh_session wykonana w terminalu lokalnym: klucz powłoki (bash, pwsh, powershell); null = SSH. */
  terminal?: string | null;
  id: string;
  explanation: string;
  script?: string;
  working_directory?: string;
  operation?: Record<string, unknown>;
  status: string;
  stdout?: string;
  stderr?: string;
  exit_code?: number | null;
}
export interface Message {
  model?: string | null;
  provider?: ChatProvider | 'debate';
  id: string;
  conversation_id: string;
  role: string;
  content: string;
  status: string;
  created_at: string;
  action?: ToolAction | null;
  images?: MessageImage[];
}
export interface TurnDiagnosticsData {
  message_id: string;
  status: string;
  content: string;
  error_type?: string | null;
  limit: number;
  events: { timestamp: string; provider: string; action: string; status: string; message: string; details: Record<string, unknown> | null }[];
}
/** Obraz dołączony do wiadomości (metadane; dane pobiera api.messageImage). */
export interface MessageImage { id: string; mime: string; width: number; height: number; name: string }
/** Obraz w szkicu wiadomości: czysty Base64 bez prefiksu data:. */
export interface ChatImage { id: string; mime: string; data: string; width: number; height: number; name: string }
export type LearningMode = 'off' | 'suggest' | 'auto';
/** Ustawienia trybu autonomicznego (backend: autonomy::Settings). */
export interface AutonomySettings {
  default_enabled: boolean; max_steps: number; max_minutes: number; max_cost_usd: number;
  response_tokens: number; agent_reasoning_effort: string; no_progress_limit: number; output_retry_tokens: number; max_consecutive_failures: number; duplicate_hints: number; model_call_timeout_seconds: number;
  auto_diagnostics: boolean; auto_shell: boolean; auto_ssh: boolean; auto_browser: boolean; confirm_destructive: boolean;
  compress_enabled: boolean; compress_at_percent: number; working_tokens: number; library_tokens: number; library_percent: number; loaded_context_tokens: number; compress_keep_steps: number; compress_model: string;
  learning_mode: LearningMode; learning_min_steps: number; learning_max_lessons: number;
  auto_resume: boolean; auto_resume_max_age_minutes: number;
  native_history: boolean; contract_retries: number;
}

export interface Bootstrap {
  autonomy?: AutonomySettings;
  autonomy_conversations?: Record<string, boolean>;
  plugins?: Plugin[];
  theme_tokens?: string[];
  proxy_enabled?: boolean;
  claude_code?: ClaudeCodeConfig;
  codex?: CodexConfig;
  auto_approve_powershell?: boolean;
  conversation_auto_approvals?: string[];
  proxy_alternative?: 'openrouter' | 'openai';
  openrouter?: OpenRouterSettings;
  openai?: OpenRouterSettings;
  fallback?: ProviderFallback;
  active_conversation_id?: string | null;
  settings: Settings;
  db_path: string;
  conversations: Conversation[];
  folders?: ConversationFolder[];
  prompts: Prompt[];
}
export interface Health {
  ok: boolean;
  status_code?: number | null;
  message: string;
  checked_at: string;
  duration_ms: number;
}
export interface TechnicalLog {
  id: number;
  timestamp_utc: string;
  level: string;
  category: string;
  action: string;
  status: string;
  message: string;
  conversation_id?: string | null;
  details_json: string | Record<string, unknown>;
}
export interface RuntimeTask {
  id: string;
  parent_task_id?: string | null;
  conversation_id: string;
  worker_conversation_id?: string | null;
  mode?: 'foreground' | 'background' | 'delegate';
  /** Agent zlecenia (mode='delegate'): claude_code, openai albo openrouter. */
  agent?: string;
  cost_usd?: number | null;
  title: string;
  status: string;
  created_at: string;
  updated_at: string;
  error?: string | null;
  result?: string | null;
}
export interface RuntimeTaskEvent {
  id: number;
  task_id: string;
  conversation_id?: string | null;
  kind: string;
  status: string;
  timestamp_utc: string;
  details: Record<string, unknown>;
}
export interface ContextBudgetPolicy {
  context_tokens: number;
  output_reserve: number;
  system_reserve: number;
}
export interface UsageSummary {
  requests: number;
  reported_requests: number;
  unknown_requests: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_creation_tokens: number;
  total_tokens: number;
  cost_usd: number;
  reported_cost_requests: number;
  estimated_cost_requests?: number;
  estimated_cost_usd?: number;
  reported_cost_usd?: number;
}
export interface LibraryMeta { schema_version?: number; description?: string; tags?: string[]; source_url?: string; product_version?: string; reviewed_at?: string; local_edits?: boolean; import_revision?: string }
export interface KnowledgeDocument {
  library_meta?: LibraryMeta;
  warnings?: { kind: string; field: string }[];
  revision?: string;
  /** Wnioski z debaty: 'unconfirmed' | 'confirmed'; puste dla zwykłych materiałów. */
  status?: string;
  /** Folder roboczy, w którym wniosek trafia do kontekstu (puste = wszędzie). */
  scope?: string;
  id: string;
  title: string;
  kind: 'skill' | 'reference';
  source_path: string;
  enabled: boolean;
  chars: number;
  updated_at: string;
  content?: string;
  builtin?: boolean;
  /** Dołączany do każdej tury, także bez trafienia w wiadomości. */
  always?: boolean;
  /** Skill: nazwa polecenia `/nazwa` (frontmatter `name` albo nazwa katalogu), opis z frontmatteru, flagi. */
  skill_name?: string;
  skill_description?: string;
  /** `disable-model-invocation`: skill wywołuje tylko użytkownik. */
  no_model?: boolean;
  /** `user-invocable: false`: skill nie reaguje na `/nazwa`. */
  no_user?: boolean;
  /** Katalog skilla; plik towarzyszący (`reference`) ma tu katalog swojego skilla. */
  skill_dir?: string;
}
/** Użycie materiałów w jednej turze (okno „Materiały”). */
export interface KnowledgeUsage { id: string; path: string; query: string; chars: number; truncated: boolean; created_at: string;
  sources: { id: string; title: string; kind: 'skill' | 'reference'; chars: number; score: number; always: boolean; cut: boolean; index_only?: boolean; revision?: string; fragment?: string; file?: string; provider?: string; task_id?: string; turn_id?: string; offset?: number; next_offset?: number; outcome?: string; delivery?: string; reason?: string; estimated_tokens?: number }[] }
export interface ContextPreview {
  text: string;
  sources: { id: string; title: string; kind: string; chars: number; updated_at: string }[];
  chars: number;
  truncated: boolean;
}
/** Wpis pamięci długoterminowej (memory.rs): `draft` zapisał asystent w rozmowie autonomicznej i czeka na zatwierdzenie. */
export interface MemoryEntry {
  id: string;
  scope: 'global' | 'project';
  folder: string;
  kind: 'user' | 'feedback' | 'fact' | 'reference';
  title: string;
  summary: string;
  content: string;
  status: 'active' | 'draft';
  source: string;
  created_at: string;
  updated_at: string;
  uses: number;
}

export interface Job {
  id: string;
  title: string;
  prompt: string;
  scheduled_at: string;
  recurrence: 'once' | 'daily' | 'weekly' | 'cron';
  cron_expr: string;
  auto_run: boolean;
  working_directory: string;
  provider: string;
  enabled: boolean;
  status: string;
  last_run_at?: string | null;
  last_error?: string | null;
  conversation_id?: string | null;
}



/** Ustawienia integracji z lokalnym Claude Code (src-tauri/src/claude_code.rs). */
export interface ClaudeCodeConfig { enabled: boolean; platform: 'auto' | 'windows' | 'linux'; binary: string; model: string; effort: string; permission_mode: string; allowed_tools: string[]; add_dirs: string[]; max_budget_usd: number; timeout_minutes: number; system_append: string }
/** Podgląd pracy Claude Code na żywo (src-tauri/src/claude_code_live.rs). */
export interface ClaudeCodeLive {
  task_id: string; conversation_id: string; worker_conversation_id: string; tool_run_id: string | null; delegate: boolean;
  phase: 'starting' | 'connected' | 'thinking' | 'tool' | 'waiting_approval' | 'finished' | 'error' | 'cancelled' | string;
  running: boolean; model: string; steps: number; current: string; message: string; cost_usd: number | null;
  started_ms: number; updated_ms: number; now_ms: number; raw_total: number; raw?: string[];
  transcript: { kind: 'text' | 'tool' | 'result' | 'info' | 'error' | string; text?: string; name?: string; summary?: string; input?: string; ok?: boolean; at_ms: number }[];
}
export interface ClaudeCodeCheck { binary: string | null; version: string | null; login_ok: boolean; model: string | null; error: string | null }

/** Ustawienia debaty dostawców AI w rozmowie (backend: debate.rs). */
export interface DebateSettings { enabled: boolean; a_provider: string; a_model: string; b_provider: string; b_model: string; moderator: string; moderator_model: string; max_rounds: number }
export interface DebateTurn { id: string; round: number; speaker: string; provider: string; model: string | null; decision: string | null; version: string | null; accepted_version: string | null; payload: string; error: string | null; read_tool_run_id: string | null; cost_usd: number | null; created_at: string }
export interface DebateRead { id: string; command: string; explanation: string; status: string; exit_code: number | null; label: string }
export interface DebateState { id: string; status: string; running: boolean; round: number; max_rounds: number; settings: DebateSettings; cost_usd: number | null; result_message_id: string | null; speaking_since?: string; error: string | null; created_at: string; updated_at: string; turns: DebateTurn[]; reads: DebateRead[]; speaking: string[] }

export interface CodexConfig { enabled: boolean; binary: string; model: string; effort: string; permission_mode: string; add_dirs: string[]; timeout_minutes: number; system_append: string }

export type PluginType = 'theme' | 'language';
export interface PluginManifest { format: 1; id: string; type: PluginType; name: string; version: string; author?: string; data: any }
export interface Plugin { id: string; type: PluginType; name: string; version: string; author: string; enabled: boolean; payload: PluginManifest; installed_at: string; updated_at: string }
export interface PluginImportResult { plugin: Plugin; action: 'installed' | 'updated'; warnings: string[] }
export interface Appearance { theme: Theme; color_theme: string; language: string }

/** Poświadczenie z sejfu (bez wartości sekretu). */
export type Credential = { id: string; name: string; kind: 'login' | 'token'; origin: string; username: string; created_at: string; updated_at: string; last_used_at: string | null };

/** Powiadomienie aplikacji (prawy górny róg): klucz zastępuje wcześniejsze o tym samym kluczu. */
export type AppNotice = { key: string; level: 'info' | 'warning' | 'error'; source: string; title: string; text: string; created_at: string };

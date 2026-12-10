// Zgodny punkt wejścia; oba formularze korzystają ze wspólnej implementacji.
import { LocalAgentSettings } from './local_agent_settings';
import type { ClaudeCodeConfig } from './types';
export function ClaudeCodeSettings({ changed }: { changed?: (config: ClaudeCodeConfig) => void }) {return <LocalAgentSettings agent="claude_code" changed={c => changed?.(c as ClaudeCodeConfig)}/>;}

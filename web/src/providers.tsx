import anthropic from './logos/anthropic.svg?raw'
import gemini from './logos/gemini.svg?raw'
import groq from './logos/groq.svg?raw'
import mistral from './logos/mistral.svg?raw'
import ollama from './logos/ollama.svg?raw'
import openai from './logos/openai.svg?raw'
import openrouter from './logos/openrouter.svg?raw'
import xai from './logos/xai.svg?raw'
import { Icon } from './ui'

export type EngineKind = 'anthropic' | 'openai' | 'ollama' | 'compatible'
export type Effort = 'low' | 'medium' | 'high' | 'max'
export type Saved = { id: string; kind: EngineKind; base_url: string; model: string; effort: Effort; effort_ok: boolean | null; is_primary: boolean; has_key: boolean; quick_model: string | null }
export type Preset = { id: string; name: string; sub: string; kind: EngineKind; url?: string; logo?: string; hint?: string }

/** Providers with a fixed address. Those marked compatible speak the same language as OpenAI. */
export const PRESETS: Preset[] = [
  { id: 'anthropic', name: 'Anthropic', sub: 'Claude', kind: 'anthropic', logo: anthropic, hint: 'sk-ant-api03-' },
  { id: 'openai', name: 'OpenAI', sub: 'GPT', kind: 'openai', logo: openai, hint: 'sk-proj-' },
  { id: 'gemini', name: 'Google', sub: 'Gemini', kind: 'compatible', url: 'https://generativelanguage.googleapis.com/v1beta/openai', logo: gemini, hint: 'AIza' },
  { id: 'openrouter', name: 'OpenRouter', sub: 'Many models', kind: 'compatible', url: 'https://openrouter.ai/api/v1', logo: openrouter, hint: 'sk-or-v1-' },
  { id: 'mistral', name: 'Mistral', sub: 'Mistral models', kind: 'compatible', url: 'https://api.mistral.ai/v1', logo: mistral },
  { id: 'groq', name: 'Groq', sub: 'Open models', kind: 'compatible', url: 'https://api.groq.com/openai/v1', logo: groq, hint: 'gsk_' },
  { id: 'xai', name: 'xAI', sub: 'Grok', kind: 'compatible', url: 'https://api.x.ai/v1', logo: xai, hint: 'xai-' },
  { id: 'ollama', name: 'Ollama', sub: 'Your machine', kind: 'ollama', logo: ollama },
  { id: 'other', name: 'Other', sub: 'Any endpoint', kind: 'compatible' },
]
export const presetOf = (e: { kind: EngineKind; base_url: string }) =>
  PRESETS.find((p) => p.kind === e.kind && (e.kind !== 'compatible' || p.url === e.base_url)) ?? PRESETS.at(-1)!

// Inlined, so the black ones can follow the theme. These are our own files, never user content.
export const Logo = ({ of }: { of: Preset }) => of.logo
  ? <span className="logo" aria-hidden dangerouslySetInnerHTML={{ __html: of.logo }} />
  : <span className="logo" aria-hidden><Icon name="code" size={18} /></span>


/** Google puts a folder name in front of every model. */
export const short = (model: string) => model.replace(/^models\//, '')

export const EFFORTS: [Effort, string][] = [['low', 'Low'], ['medium', 'Medium'], ['high', 'High'], ['max', 'Max']]
export const EffortPick = ({ value, onValue, disabled, label }: { value: Effort; onValue: (e: Effort) => void; disabled?: boolean; label: string }) =>
  <div className="tabs" role="group" aria-label={label}>{EFFORTS.map(([v, t]) => <button key={v} type="button" disabled={disabled} aria-pressed={v === value} onClick={() => v !== value && onValue(v)}>{t}</button>)}</div>

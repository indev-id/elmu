import { NAME, named } from './brand'
export type Role = 'admin' | 'member' | 'viewer'
export type User = { id: string; email: string; name: string; role: Role; choose_password?: boolean; password?: boolean }
export type Code = { url: string; version: string }
/** Company sign-in, when an admin set it up. */
export type Sso = { label: string; provider?: string; admin_passwords_only: boolean }
export type Status = { has_admin: boolean; user: User | null; workspace: string | null; source?: Code; sso?: Sso | null; setup?: { done: boolean; ai: string | null; sources: number } }
export type Kind = 'postgres' | 'mysql' | 'sqlserver' | 'bigquery' | 'mongodb' | 'files'
export type Check = { outcome: 'pass' | 'warn' | 'fail'; title: string; detail: string }
export type Column = { name: string; type: string; masked: boolean; note?: string; range?: [string, string] }
export type Table = { schema: string; name: string; approx_rows: number | null; columns: Column[]; allowed?: boolean; note?: string }
export type Inspection = { checks: Check[]; tables: Table[]; documents?: number }
export type SourceRow = { id: string; kind: Kind; brand: string; name: string; description: string; logo?: string; active: boolean; tables: number; people: number; place: string; created_at: string }
export type Target = { host: string; port: number; database: string; user: string; tls?: string; srv?: boolean; auth_db?: string; region?: string; prefix?: string; include?: string[]; exclude?: string[] }
export type RuleKind = 'scope' | 'never' | 'answer'
export type AiRule = { id?: string; kind: RuleKind; text: string; on: boolean }
export type WebVia = 'provider' | 'brave' | 'tavily' | 'searxng'
export type WebSites = 'any' | 'only' | 'except'
export type WebSettings = { on: boolean; via: WebVia; url: string; has_key: boolean; sites: WebSites; domains: string[]; native: boolean }
export type Detect = 'email' | 'phone' | 'card' | 'iban' | 'ip' | 'custom'
/** A privacy rule for a whole source. `values` and `columns` are enforced by Elmu on every result; `guide` is told to the AI. */
export type Rule = { type: 'values'; detect: Detect; pattern?: string; on: boolean } | { type: 'columns'; names: string[]; on: boolean } | { type: 'guide'; text: string; on: boolean }
export type Source = { id: string; kind: Kind; brand: string; name: string; description: string; logo?: string; active: boolean; place: string; tables: Table[]; rules: Rule[]; checks?: Check[]; target?: Target; checked_at?: string }
export type Rows = { columns: string[]; rows: (string | number | boolean | null)[][]; truncated: boolean }
export type Person = User & { disabled: boolean; sources: string[]; created_at: string; last_login_at: string | null; choose_password: boolean; password: boolean; sign_ins: SignInLink[] }
export type SignInLink = { kind: 'google' | 'microsoft' | 'okta' | 'other'; email: string; created_at: string; last_used_at: string | null }
export type Invite = { id: string; email: string; name: string; role: Role; sources: string[]; created_at: string; expires_at: string; invited_by: string | null }

export type ChatRow = { id: string; title: string; project_id: string | null; updated_at: string; state: 'busy' | 'done' | 'stopped'; unread?: boolean }
export type Project = { id: string; name: string }
export type Library = { projects: Project[]; chats: ChatRow[]; reports?: number | null }

export class ApiError extends Error {
  constructor(message: string, public status: number) { super(message) }
}

export async function api<T = unknown>(path: string, body?: unknown, method = body === undefined ? 'GET' : 'POST', signal?: AbortSignal): Promise<T> {
  let res: Response
  try {
    res = await fetch('/api' + path, {
      method, signal,
      headers: { 'x-elmu': '1', ...(body === undefined ? {} : { 'content-type': 'application/json' }) },
      body: body === undefined ? undefined : JSON.stringify(body),
    })
  } catch {
    throw new ApiError(`${NAME} is not answering. Check that the server is running.`, 0)
  }
  const data = await res.json().catch(() => null)
  if (!res.ok) throw new ApiError(data?.error ? named(data.error) : `Something went wrong (error ${res.status}).`, res.status)
  return data as T
}

/** What the server needs to know about each table, notes included. */
export const choices = (tables: Table[]) => tables.map((t) => ({
  schema: t.schema, name: t.name, allowed: !!t.allowed, masked: t.columns.filter((c) => c.masked).map((c) => c.name),
  note: t.note ?? '', notes: Object.fromEntries(t.columns.filter((c) => c.note).map((c) => [c.name, c.note])),
}))
export const count = (n: number, one: string, many = one + 's') => `${n.toLocaleString('en')} ${n === 1 ? one : many}`

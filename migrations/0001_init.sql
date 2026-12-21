create table settings (
  key text primary key,
  value jsonb not null
);

create table users (
  id uuid primary key,
  email text not null unique check (email = lower(email)),
  name text not null,
  password_hash text not null,
  role text not null check (role in ('admin', 'member', 'viewer')),
  disabled boolean not null default false,
  created_at timestamptz not null default now()
);

-- Only hashes of session and invite tokens are stored.
create table sessions (
  token_hash bytea primary key,
  user_id uuid not null references users on delete cascade,
  created_at timestamptz not null default now(),
  expires_at timestamptz not null
);
create index sessions_user on sessions (user_id);

create table invites (
  id uuid primary key,
  email text not null check (email = lower(email)),
  role text not null check (role in ('admin', 'member', 'viewer')),
  token_hash bytea not null unique,
  invited_by uuid references users on delete set null,
  created_at timestamptz not null default now(),
  expires_at timestamptz not null,
  accepted_at timestamptz
);

-- secret columns hold XChaCha20-Poly1305 ciphertext bound to the row id.
create table ai_providers (
  id uuid primary key,
  kind text not null check (kind in ('anthropic', 'openai', 'ollama', 'compatible')),
  base_url text not null,
  model text not null,
  secret bytea,
  position int not null default 0,
  created_at timestamptz not null default now()
);

create table sources (
  id uuid primary key,
  kind text not null check (kind in ('postgres', 'mysql')),
  name text not null,
  config jsonb not null,
  secret bytea not null,
  checks jsonb not null default '[]',
  checked_at timestamptz not null default now(),
  created_by uuid references users on delete set null,
  created_at timestamptz not null default now()
);

create table source_tables (
  source_id uuid not null references sources on delete cascade,
  schema_name text not null,
  table_name text not null,
  approx_rows bigint,
  allowed boolean not null,
  columns jsonb not null,
  primary key (source_id, schema_name, table_name)
);

create table source_grants (
  source_id uuid not null references sources on delete cascade,
  user_id uuid not null references users on delete cascade,
  primary key (source_id, user_id)
);

create table audit_log (
  id bigint generated always as identity primary key,
  at timestamptz not null default now(),
  user_id uuid references users on delete set null,
  action text not null,
  detail jsonb not null default '{}'
);
create index audit_log_at on audit_log (at desc);

-- AI apps, such as Claude, that people connect over MCP. Each app registers itself, and each person
-- approves it with the sources it may read. Codes and tokens are stored as hashes only.
create table oauth_clients (
    id text primary key,
    secret_hash bytea,
    name text not null,
    uri text not null default '',
    redirect_uris text[] not null,
    created_at timestamptz not null default now()
);

create table app_connections (
    id uuid primary key default gen_random_uuid(),
    user_id uuid not null references users(id) on delete cascade,
    client_id text not null references oauth_clients(id) on delete cascade,
    source_ids uuid[] not null default '{}',
    created_at timestamptz not null default now(),
    last_used_at timestamptz,
    unique (user_id, client_id)
);

create table oauth_codes (
    hash bytea primary key,
    client_id text not null references oauth_clients(id) on delete cascade,
    user_id uuid not null references users(id) on delete cascade,
    source_ids uuid[] not null,
    redirect_uri text not null,
    challenge text not null,
    expires_at timestamptz not null
);

create table oauth_tokens (
    hash bytea primary key,
    connection_id uuid not null references app_connections(id) on delete cascade,
    kind text not null check (kind in ('access', 'refresh')),
    expires_at timestamptz not null,
    created_at timestamptz not null default now()
);
create index oauth_tokens_connection on oauth_tokens (connection_id);

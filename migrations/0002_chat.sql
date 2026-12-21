create table chats (
  id uuid primary key,
  user_id uuid not null references users on delete cascade,
  title text not null,
  source_ids uuid[] not null,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create index chats_user on chats (user_id, updated_at desc);

-- parts is what the person sees: text, queries with their (already masked) rows, and charts.
create table messages (
  id bigint generated always as identity primary key,
  chat_id uuid not null references chats on delete cascade,
  role text not null check (role in ('user', 'assistant')),
  parts jsonb not null,
  error text,
  created_at timestamptz not null default now()
);
create index messages_chat on messages (chat_id, id);

create table usage_events (
  id bigint generated always as identity primary key,
  at timestamptz not null default now(),
  user_id uuid references users on delete set null,
  kind text not null,
  model text not null,
  input_tokens bigint not null,
  cached_tokens bigint not null,
  output_tokens bigint not null
);
create index usage_events_at on usage_events (at desc);

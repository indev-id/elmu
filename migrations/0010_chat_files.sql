-- When the person last opened each chat, so an answer they have seen loses its dot.
alter table chats add column read_at timestamptz not null default now();

-- Files attached to questions. Images keep their bytes, to show and to send to the model;
-- documents keep only the text read from them.
create table uploads (
  id uuid primary key,
  user_id uuid not null references users on delete cascade,
  chat_id uuid references chats on delete cascade,
  name text not null,
  mime text not null,
  size integer not null,
  kind text not null check (kind in ('image', 'document')),
  data bytea,
  text text,
  created_at timestamptz not null default now()
);
create index uploads_chat on uploads (chat_id);
create index uploads_unused on uploads (created_at) where chat_id is null;

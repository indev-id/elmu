-- Chat widgets that other websites embed, what they know, and the conversations visitors have with them.
create table embeds (
  id uuid primary key default gen_random_uuid(),
  -- The public id in the snippet. Knowing it lets a page show the widget; the allowed sites decide where.
  key text not null unique,
  name text not null,
  -- Off until an admin has allowed a website and turned it on.
  active boolean not null default false,
  -- Colour, shape, position, title, greeting, logo and the like.
  look jsonb not null default '{}',
  -- What the assistant is for, in the admin's words, and how it should sound.
  purpose text not null default '',
  tone jsonb not null default '{}',
  source_ids uuid[] not null default '{}',
  web boolean not null default false,
  uploads boolean not null default false,
  -- Whether answers may show records about one person or order, rather than totals only.
  records boolean not null default false,
  access text not null default 'public' check (access in ('public', 'verified')),
  -- Signs visitor tokens for verified access. Sealed in the vault.
  secret bytea,
  origins text[] not null default '{}',
  limits jsonb not null default '{}',
  created_by uuid references users on delete set null,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);

-- Reference documents, such as an SOP or a price list, written here or read from a file.
create table embed_docs (
  id uuid primary key default gen_random_uuid(),
  embed_id uuid not null references embeds on delete cascade,
  title text not null,
  kind text not null check (kind in ('written', 'file')),
  file_name text,
  body text not null,
  active boolean not null default true,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create index embed_docs_embed on embed_docs (embed_id, created_at);

create table embed_chats (
  id uuid primary key default gen_random_uuid(),
  embed_id uuid not null references embeds on delete cascade,
  -- A digest of the visitor's random id, or of the verified person's id.
  visitor bytea not null,
  person text,
  person_name text,
  title text not null default '',
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create index embed_chats_embed on embed_chats (embed_id, updated_at desc);
create index embed_chats_visitor on embed_chats (embed_id, visitor, updated_at desc);

create table embed_messages (
  id bigint generated always as identity primary key,
  chat_id uuid not null references embed_chats on delete cascade,
  role text not null check (role in ('user', 'assistant')),
  parts jsonb not null,
  error text,
  created_at timestamptz not null default now()
);
create index embed_messages_chat on embed_messages (chat_id, id);

-- Files visitors attach, when a widget allows it.
create table embed_files (
  id uuid primary key,
  embed_id uuid not null references embeds on delete cascade,
  visitor bytea not null,
  chat_id uuid references embed_chats on delete cascade,
  name text not null,
  mime text not null,
  size integer not null,
  kind text not null check (kind in ('image', 'document')),
  data bytea,
  body text,
  created_at timestamptz not null default now()
);

alter table usage_events add column embed_id uuid references embeds on delete set null;

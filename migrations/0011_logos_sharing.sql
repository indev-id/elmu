-- A logo the admin uploaded for a source, as a small data: URL. Empty means the brand's own logo.
alter table sources add column logo text not null default '';

-- A chat shared with others, read-only. Each chat has at most one share.
-- `upto` is the last message included: later messages stay private until the owner updates the link.
create table chat_shares (
  chat_id uuid primary key references chats(id) on delete cascade,
  token text not null unique,
  mode text not null check (mode in ('public', 'password', 'members')),
  password_hash text,
  upto bigint not null,
  created_at timestamptz not null default now(),
  updated_at timestamptz not null default now()
);
create table chat_share_members (
  chat_id uuid not null references chat_shares(chat_id) on delete cascade,
  user_id uuid not null references users(id) on delete cascade,
  primary key (chat_id, user_id)
);
create index chat_share_members_user on chat_share_members (user_id);

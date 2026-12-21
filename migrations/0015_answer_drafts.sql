-- What an answer has done so far, saved as it goes. When an answer finishes it becomes a message and its
-- draft is removed. A draft still here when Elmu starts belongs to an answer cut off by a restart or crash,
-- and is kept as an interrupted answer, with whatever it had found.
create table answer_drafts (
  chat_id uuid primary key references chats (id) on delete cascade,
  parts jsonb not null default '[]',
  updated_at timestamptz not null default now()
);

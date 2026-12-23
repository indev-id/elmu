-- "This looks wrong": a copy of the answer as it was, so an admin can judge it even after the chat is gone.
-- Reporting is the only way an admin sees a private chat, and only the one question and answer.
create table answer_reports (
  id uuid primary key default gen_random_uuid(),
  user_id uuid not null references users on delete cascade,
  message_id bigint references messages on delete set null,
  question text not null,
  parts jsonb not null,
  note text not null default '',
  source_ids uuid[] not null default '{}',
  state text not null default 'open' check (state in ('open', 'fixed', 'dismissed')),
  -- What the admin told the person who reported it.
  reply text not null default '',
  created_at timestamptz not null default now(),
  handled_at timestamptz,
  handled_by uuid references users on delete set null
);
create unique index answer_reports_once on answer_reports (message_id) where message_id is not null;
create index answer_reports_state on answer_reports (state, created_at desc);

-- What an admin wrote so later answers get it right. The AI is told one only when the person asking may use
-- every source it is about.
create table corrections (
  id uuid primary key default gen_random_uuid(),
  text text not null,
  source_ids uuid[] not null default '{}',
  active boolean not null default true,
  report_id uuid references answer_reports on delete set null,
  created_by uuid references users on delete set null,
  created_at timestamptz not null default now()
);

-- Questions a person keeps to ask again. All runs of one go into one chat, so its answers line up over time.
create table saved_questions (
  id uuid primary key default gen_random_uuid(),
  user_id uuid not null references users on delete cascade,
  title text not null,
  question text not null,
  source_ids uuid[] not null,
  -- The lookups behind the answer it was saved from, so a later run counts the same way.
  lookups jsonb not null default '[]',
  message_id bigint references messages on delete set null,
  chat_id uuid references chats on delete set null,
  last_run_at timestamptz,
  created_at timestamptz not null default now()
);
create unique index saved_questions_once on saved_questions (message_id) where message_id is not null;
create index saved_questions_user on saved_questions (user_id, created_at desc);

create table schedules (
  saved_id uuid primary key references saved_questions on delete cascade,
  every text not null check (every in ('day', 'weekday', 'week', 'month')),
  at time not null,
  -- Monday is 1. For a month, 29 to 31 mean its last day when it is shorter.
  weekday int not null default 1 check (weekday between 1 and 7),
  month_day int not null default 1 check (month_day between 1 and 31),
  zone text not null,
  email boolean not null default false,
  paused boolean not null default false,
  next_at timestamptz not null,
  running boolean not null default false,
  tries int not null default 0,
  last_at timestamptz,
  -- Why the last run or its email did not work.
  problem text
);
create index schedules_due on schedules (next_at) where not paused;

-- Two more kinds of source.
alter table sources drop constraint sources_kind_check;
alter table sources add constraint sources_kind_check check (kind in ('postgres', 'mysql', 'sqlserver', 'bigquery', 'mongodb', 'files'));

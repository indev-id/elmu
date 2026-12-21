create table projects (
  id uuid primary key,
  user_id uuid not null references users on delete cascade,
  name text not null,
  created_at timestamptz not null default now()
);
create index projects_user on projects (user_id, created_at);
-- Deleting a project keeps its chats.
alter table chats add column project_id uuid references projects on delete set null;
create index chats_project on chats (project_id);

create extension if not exists pg_trgm;

-- What was said and charted, without the rows a query returned: those are data, not conversation.
create function message_text(parts jsonb) returns text language sql immutable parallel safe as $$
  select left(coalesce(string_agg(coalesce(p->>'text', p->>'title'), E'\n' order by n), ''), 100000)
  from jsonb_array_elements(parts) with ordinality x(p, n)
$$;
-- 'simple' treats every language alike, so nothing is stemmed as if it were English.
alter table messages
  add column body text generated always as (message_text(parts)) stored,
  add column search tsvector generated always as (to_tsvector('simple', message_text(parts))) stored;

-- One set of words per chat: its title (weight A) and everything said in it (weight D).
-- Searching this, and opening messages only for the chats that are shown, stays quick over a long history.
alter table chats add column words tsvector not null default '';

create function chat_title_words() returns trigger language plpgsql as $$ begin
  new.words := setweight(to_tsvector('simple', new.title), 'A') || ts_filter(new.words, '{d}');
  return new;
end $$;
create trigger chat_title_words before insert or update of title on chats for each row execute function chat_title_words();

create function chat_message_words() returns trigger language plpgsql as $$ begin
  update chats set words = words || new.search where id = new.chat_id;
  return null;
exception when program_limit_exceeded then
  -- A chat can outgrow what one entry holds. Keeping the message matters more than indexing it.
  return null;
end $$;
create trigger chat_message_words after insert on messages for each row execute function chat_message_words();

do $$ declare m record; begin
  update chats set title = title;
  for m in select chat_id, search from messages order by id loop
    begin
      update chats set words = words || m.search where id = m.chat_id;
    exception when program_limit_exceeded then null;
    end;
  end loop;
end $$;
create index chats_words on chats using gin (words);

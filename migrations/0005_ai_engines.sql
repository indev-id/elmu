-- Any number of AI models can be saved. One is primary, and it answers.
alter table ai_providers
  add column effort text not null default 'medium' check (effort in ('low', 'medium', 'high', 'max')),
  -- Whether the model took that effort. Null until it has been tried.
  add column effort_ok boolean,
  add column is_primary boolean not null default false;
update ai_providers set is_primary = true where id = (select id from ai_providers order by position, created_at limit 1);
create unique index ai_providers_primary on ai_providers (is_primary) where is_primary;
alter table ai_providers drop column position;

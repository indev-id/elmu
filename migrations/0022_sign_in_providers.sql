-- Each provider an admin has set up. At most one is in use at a time.
create table sign_in_providers (
  kind text primary key check (kind in ('google', 'microsoft', 'okta', 'other')),
  issuer text not null,
  client_id text not null,
  -- Sealed with Elmu's secret key.
  secret text not null,
  label text not null,
  domains text[] not null default '{}',
  role text not null default 'member',
  active boolean not null default false,
  updated_at timestamptz not null default now()
);
create unique index sign_in_providers_one_active on sign_in_providers (active) where active;

-- Who has signed in through which provider, by the provider's id for them ("issuer subject").
create table sign_in_links (
  user_id uuid not null references users (id) on delete cascade,
  kind text not null,
  subject text not null unique,
  email text not null,
  created_at timestamptz not null default now(),
  last_used_at timestamptz,
  primary key (user_id, kind)
);

-- What was set up before, as the one provider in use.
insert into sign_in_providers (kind, issuer, client_id, secret, label, domains, role, active)
select case
    when value->>'provider' in ('google', 'microsoft', 'okta', 'other') then value->>'provider'
    when value->>'issuer' like '%accounts.google.com%' then 'google'
    when value->>'issuer' like '%login.microsoftonline.com%' then 'microsoft'
    when value->>'issuer' like '%.okta.com%' or value->>'issuer' like '%.oktapreview.com%' then 'okta'
    else 'other' end,
  value->>'issuer', value->>'client_id', value->>'secret', value->>'label',
  array(select jsonb_array_elements_text(coalesce(value->'domains', '[]'::jsonb))),
  coalesce(value->>'role', 'member'), true
from settings where key = 'sso';

insert into settings (key, value)
select 'sign_in', jsonb_build_object('admin_passwords_only', coalesce((value->>'admin_passwords_only')::boolean, false))
from settings where key = 'sso';

insert into sign_in_links (user_id, kind, subject, email, last_used_at)
select id, coalesce((select kind from sign_in_providers where active), 'other'), sso_subject, email, last_login_at
from users where sso_subject is not null;

delete from settings where key = 'sso';
alter table users drop column sso_subject;

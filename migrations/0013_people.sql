-- When each person last signed in, and whether an admin set their password for them.
alter table users add column last_login_at timestamptz;
alter table users add column choose_password boolean not null default false;
update users u set last_login_at = a.at from (
  select user_id, max(at) at from audit_log where action in ('login', 'invite.accepted', 'password.reset', 'setup.admin_created') and user_id is not null group by user_id
) a where a.user_id = u.id;

-- An invite carries the name guessed from the email and the sources the person gets on joining.
alter table invites add column name text not null default '';
alter table invites add column source_ids uuid[] not null default '{}';

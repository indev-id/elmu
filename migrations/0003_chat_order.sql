-- People arrange their own chats. A higher position sits nearer the top, so new chats start there.
create sequence chat_positions;
alter table chats add column position bigint;
update chats c set position = o.n from (select id, row_number() over (order by updated_at, id) n from chats) o where o.id = c.id;
select setval('chat_positions', (select count(*) + 1 from chats));
alter table chats alter column position set default nextval('chat_positions'), alter column position set not null;
alter sequence chat_positions owned by chats.position;
drop index chats_user;
create index chats_user on chats (user_id, position desc);

-- Projects keep the order the person puts them in. Lower comes first.
alter table projects add column position bigint not null default 0;
update projects p set position = o.n from (select id, row_number() over (partition by user_id order by created_at, id) n from projects) o where o.id = p.id;

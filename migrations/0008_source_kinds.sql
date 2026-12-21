-- More kinds of source, a brand for the logo people recognise, and a switch to pause one.
alter table sources drop constraint sources_kind_check;
alter table sources add constraint sources_kind_check check (kind in ('postgres', 'mysql', 'mongodb', 'files'));
alter table sources add column brand text not null default '';
alter table sources add column active boolean not null default true;
update sources set brand = 'sample' where config->>'database' = 'elmu_sample';

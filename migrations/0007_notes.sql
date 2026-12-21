-- What a table is about, in the admin's words. Column notes live in `columns`.
alter table source_tables add column note text not null default '';

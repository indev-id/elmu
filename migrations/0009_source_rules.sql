-- What a source is for, and privacy rules for the whole source.
alter table sources add column description text not null default '';
alter table sources add column rules jsonb not null default '[]';

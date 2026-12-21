-- Files in a file source, and the text of its documents split into passages, so the AI can find
-- what it needs without opening every file. Text is masked before it is stored here.
alter table sources
    add column docs_read boolean not null default true,
    add column docs_private boolean not null default true,
    add column index_state text not null default 'idle',
    add column index_done integer not null default 0,
    add column index_total integer not null default 0,
    add column index_started timestamptz,
    add column index_finished timestamptz,
    add column index_error text,
    -- What the masking was when documents were read. When it changes, they are read again.
    add column index_mask text not null default '';

create table source_files (
    source_id uuid not null references sources(id) on delete cascade,
    -- The path inside the source's folder, as people see it, and the object's full key in the bucket.
    key text not null,
    object text not null,
    size bigint not null,
    etag text not null,
    modified timestamptz,
    sort text not null,
    -- listed: not read (yet); read: in the search; skipped or failed: with the reason in note.
    status text not null default 'listed',
    note text not null default '',
    passages integer not null default 0,
    -- The version of the file last read, so a file is only read again when it changes.
    read_etag text,
    read_at timestamptz,
    primary key (source_id, key)
);
create index source_files_recent on source_files (source_id, modified desc);

create table source_passages (
    id bigserial primary key,
    source_id uuid not null,
    key text not null,
    n integer not null,
    body text not null,
    search tsvector not null,
    foreign key (source_id, key) references source_files (source_id, key) on delete cascade
);
create index source_passages_search on source_passages using gin (search);
create index source_passages_file on source_passages (source_id, key, n);

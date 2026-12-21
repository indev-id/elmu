-- What a file table's files have in common, such as daily-sales/####-##-##.csv. It stays the same when the
-- table's name changes as files come and go, so its sharing, masks and notes can follow it.
alter table source_tables add column origin text;

#!/bin/sh
# The login Elmu uses: it can read the shop schema and nothing else.
set -eu
psql -v ON_ERROR_STOP=1 -v pw="${DEMO_READER_PASSWORD:?}" --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" <<'SQL'
create role elmu_reader login password :'pw';
revoke all on schema public from public;
grant connect on database shop to elmu_reader;
grant usage on schema shop to elmu_reader;
grant select on all tables in schema shop to elmu_reader;
alter role elmu_reader set default_transaction_read_only = on;
alter role elmu_reader set search_path = shop;
SQL

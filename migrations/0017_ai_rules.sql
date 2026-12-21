-- House rules, one block of text, become a list of rules, each with a kind and an on/off switch.
-- Each non-empty line of the old text becomes one "how to answer" rule.
insert into settings (key, value)
select 'ai_rules', coalesce(jsonb_agg(jsonb_build_object('id', gen_random_uuid(), 'kind', 'answer', 'text', x.line, 'on', true) order by x.n), '[]'::jsonb)
from settings s
cross join lateral (
  select btrim(regexp_replace(btrim(l, E' \t\r'), '^[-*•]\s*', '')) as line, n
  from regexp_split_to_table(s.value #>> '{}', E'\n') with ordinality as t(l, n)
) x
where s.key = 'house_rules' and x.line <> ''
on conflict (key) do nothing;
delete from settings where key = 'house_rules';

-- An optional smaller model on the same provider, for small jobs such as drafting notes. Empty means the main model.
alter table ai_providers add column quick_model text;

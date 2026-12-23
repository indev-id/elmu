-- Deleting a chat looks for what points at it; without these, that reads the whole table each time.
create index embed_files_chat on embed_files (chat_id) where chat_id is not null;
create index saved_questions_chat on saved_questions (chat_id) where chat_id is not null;

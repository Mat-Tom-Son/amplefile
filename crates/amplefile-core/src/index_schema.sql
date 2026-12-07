CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE files (
  path TEXT PRIMARY KEY,
  size INTEGER NOT NULL,
  mtime_ms REAL NOT NULL,
  identity TEXT,
  sha256 TEXT,
  status TEXT NOT NULL,
  indexed_at TEXT,
  in_progress INTEGER NOT NULL DEFAULT 0,
  unfinished_reads INTEGER NOT NULL DEFAULT 0,
  reason TEXT,
  reader_version INTEGER NOT NULL DEFAULT 0,
  reader_tries INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX files_sha256 ON files(sha256);
CREATE TABLE conversations (
  conversation_id TEXT PRIMARY KEY,
  identity TEXT,
  truncated INTEGER NOT NULL DEFAULT 0,
  title TEXT NOT NULL
);
CREATE TABLE chat_messages (
  conversation_id TEXT NOT NULL,
  message_id TEXT NOT NULL,
  role TEXT NOT NULL,
  created_at TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  PRIMARY KEY (conversation_id, message_id)
);
CREATE INDEX chat_messages_sha256 ON chat_messages(sha256);
CREATE TABLE contents (
  sha256 TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  chunk_count INTEGER NOT NULL,
  truncated INTEGER NOT NULL,
  extracted_at TEXT NOT NULL
);
CREATE TABLE chunks (
  id INTEGER PRIMARY KEY,
  sha256 TEXT NOT NULL,
  ordinal INTEGER NOT NULL,
  location TEXT NOT NULL,
  -- The chunk's text, raw-deflated: it is read back only for excerpts and embedding.
  body BLOB NOT NULL,
  UNIQUE (sha256, ordinal)
);
-- Contentless: the full-text index keeps only its index, never a copy of the text.
CREATE VIRTUAL TABLE chunk_text USING fts5(text, content = '', contentless_delete = 1, tokenize = 'porter unicode61');
-- One row per chunk the embedder has seen: its encoded vector, or an empty
-- blob when the embedder gave none for it.
CREATE TABLE vectors (
  chunk_id INTEGER NOT NULL,
  embedder TEXT NOT NULL,
  encoded BLOB NOT NULL,
  PRIMARY KEY (chunk_id, embedder)
) WITHOUT ROWID;
CREATE TABLE embedding_tries (
  chunk_id INTEGER NOT NULL,
  embedder TEXT NOT NULL,
  tries INTEGER NOT NULL CHECK (tries BETWEEN 1 AND 2),
  PRIMARY KEY (chunk_id, embedder)
) WITHOUT ROWID;
PRAGMA user_version=16;

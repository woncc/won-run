CREATE TABLE IF NOT EXISTS items (
    id INTEGER PRIMARY KEY, kind INTEGER DEFAULT 0, sortId INTEGER,
    name TEXT, path TEXT, workdir TEXT, args TEXT, desc TEXT, abbr TEXT,
    alias TEXT, pinned INTEGER DEFAULT 0, hotkey TEXT, gesture TEXT, sub INTEGER DEFAULT 0, include TEXT, exclude TEXT
);
CREATE INDEX IF NOT EXISTS idx_items_kind ON items(kind, sortId, id);
CREATE TABLE IF NOT EXISTS cmd_stats (
    key TEXT PRIMARY KEY, count INTEGER DEFAULT 0, last_run INTEGER
);
CREATE TABLE IF NOT EXISTS favourites (prefix TEXT PRIMARY KEY, name TEXT);

-- Both indexes are rebuilt inside the catalog replacement transaction.
CREATE TABLE IF NOT EXISTS final_items (
    id INTEGER PRIMARY KEY, srcId INTEGER, kind INTEGER,
    path TEXT, workdir TEXT, args TEXT, name TEXT, desc TEXT, abbr TEXT,
    hotkey TEXT, luaRef INTEGER, extPlugin TEXT, extCmdId TEXT, iconIdx INTEGER DEFAULT -1
);
CREATE VIRTUAL TABLE IF NOT EXISTS final_items_fts
    USING fts5(name, tokenize='trigram', content='final_items', content_rowid='id');
CREATE VIRTUAL TABLE IF NOT EXISTS final_items_fts_abbr
    USING fts5(abbr, content='final_items', content_rowid='id');

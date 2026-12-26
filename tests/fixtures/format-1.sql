-- The schema of format 1 as released in 0.1.2.
CREATE TABLE memories (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  text TEXT NOT NULL,
  kind TEXT NOT NULL,
  source_uri TEXT NOT NULL,
  context TEXT,
  key TEXT,
  metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_type(metadata) = 'object'),
  created_at TEXT NOT NULL,
  supersedes TEXT REFERENCES memories (id) ON DELETE SET NULL,
  retired_at TEXT,
  retired_source TEXT REFERENCES memories (id) ON DELETE CASCADE,
  retired_by TEXT REFERENCES memories (id) ON DELETE CASCADE,
  CHECK ((retired_at IS NULL) = (retired_by IS NULL)),
  CHECK ((retired_at IS NULL) = (retired_source IS NULL))
) STRICT;

CREATE INDEX memories_active_key ON memories (key) WHERE key IS NOT NULL AND retired_at IS NULL;
CREATE INDEX memories_length ON memories (length(text));
CREATE INDEX memories_supersedes ON memories (supersedes) WHERE supersedes IS NOT NULL;
CREATE INDEX memories_retired_source ON memories (retired_source) WHERE retired_source IS NOT NULL;
CREATE INDEX memories_retired_by ON memories (retired_by) WHERE retired_by IS NOT NULL;

CREATE TABLE dependencies (
  memory_id TEXT NOT NULL REFERENCES memories (id) ON DELETE CASCADE,
  depends_on TEXT NOT NULL REFERENCES memories (id) ON DELETE CASCADE,
  PRIMARY KEY (memory_id, depends_on)
) STRICT, WITHOUT ROWID;

CREATE INDEX dependencies_reverse ON dependencies (depends_on);

CREATE TABLE settings (
  name TEXT PRIMARY KEY,
  value ANY NOT NULL,
  min ANY NOT NULL,
  max ANY NOT NULL,
  CHECK (value BETWEEN min AND max)
) STRICT, WITHOUT ROWID;
INSERT INTO settings VALUES
  ('contextWeight', 0.5, 0.0, 10.0),
  ('habitWeight', 0.25, 0.0, 10.0),
  ('fadingWeight', 0.5, 0.0, 1.0),
  ('fadingHalvings', 6.0, 0.0, 100.0),
  ('relevanceFloor', 0.5, 0.0, 1.0),
  ('scoreDrop', 0.6, 0.0, 1.0),
  ('similarLimit', 3, 0, 20),
  ('textLength', 600, 50, 16000),
  ('fadedTextLength', 200, 50, 16000),
  ('enduranceLimit', 5, 0, 1000),
  ('dailyDeletions', 20, 0, 1000000);

-- Unused active days until a kind is fully faded, whether it is then deleted, and whether it
-- belongs to the core profile. Kinds without a row follow 'other', and replaced versions
-- follow 'retired'.
CREATE TABLE retention (
  kind TEXT PRIMARY KEY,
  days INTEGER CHECK (days > 0),
  deletes INTEGER NOT NULL CHECK (deletes IN (0, 1)),
  core INTEGER NOT NULL CHECK (core IN (0, 1))
) STRICT, WITHOUT ROWID;
INSERT INTO retention VALUES
  ('identity', NULL, 0, 1),
  ('preference', NULL, 0, 1),
  ('decision', NULL, 0, 0),
  ('procedure', NULL, 0, 0),
  ('fact', 180, 1, 0),
  ('observation', 180, 1, 0),
  ('retired', 180, 1, 0),
  ('other', 180, 0, 0);

-- Counts the days on which the store was used.
CREATE TABLE clock (
  only INTEGER PRIMARY KEY CHECK (only = 1),
  day TEXT NOT NULL,
  tick INTEGER NOT NULL
) STRICT;
INSERT INTO clock VALUES (1, '', 0);

CREATE TABLE usage (
  seq INTEGER PRIMARY KEY REFERENCES memories (seq) ON DELETE CASCADE,
  uses INTEGER NOT NULL DEFAULT 0,
  used_on INTEGER NOT NULL
) STRICT;

CREATE VIRTUAL TABLE memories_fts USING fts5 (
  text, context, content = 'memories', content_rowid = 'seq', tokenize = 'porter unicode61 remove_diacritics 2'
);
INSERT INTO memories_fts (memories_fts, rank) VALUES ('secure-delete', 1);
-- A word in the text counts for more than one in the situation it was stored in.
INSERT INTO memories_fts (memories_fts, rank) VALUES ('rank', 'bm25(1.0, 0.5)');

CREATE TRIGGER memories_indexed AFTER INSERT ON memories BEGIN
  INSERT INTO memories_fts (rowid, text, context) VALUES (new.seq, new.text, new.context);
  INSERT INTO usage (seq, used_on) SELECT new.seq, tick FROM clock;
END;
CREATE TRIGGER memories_unindexed AFTER DELETE ON memories BEGIN
  INSERT INTO memories_fts (memories_fts, rowid, text, context) VALUES ('delete', old.seq, old.text, old.context);
END;

-- Maps a row to a record; status and update time are derived.
CREATE VIEW records AS
SELECT seq, id, key, retired_at, json_object(
  'id', id,
  'text', text,
  'kind', kind,
  'source', json_object('uri', source_uri),
  'context', context,
  'key', key,
  'dependencies', json((SELECT json_group_array(depends_on) FROM dependencies WHERE memory_id = id)),
  'metadata', json(metadata),
  'createdAt', created_at,
  'updatedAt', coalesce(retired_at, created_at),
  'status', CASE WHEN retired_at IS NULL THEN 'active' WHEN retired_source = id THEN 'superseded' ELSE 'invalidated' END,
  'supersedes', supersedes,
  'retiredBy', retired_by
) AS record
FROM memories;

-- How much of its retention period a memory has used up. Earlier use stretches the period.
CREATE VIEW vitality AS
SELECT seq, deletes, idle * 1.0 / (days * endurance) AS wear, days * endurance - idle AS days_left
FROM (
  SELECT m.seq, r.days, r.deletes, clock.tick - u.used_on AS idle,
    CASE WHEN m.retired_at IS NOT NULL THEN 1
      ELSE 1 + min(u.uses, (SELECT value FROM settings WHERE name = 'enduranceLimit')) END AS endurance
  FROM memories m JOIN usage u ON u.seq = m.seq CROSS JOIN clock
  JOIN retention r ON r.kind = CASE
    WHEN m.retired_at IS NOT NULL THEN 'retired'
    WHEN EXISTS (SELECT 1 FROM retention WHERE kind = m.kind) THEN m.kind
    ELSE 'other' END
);

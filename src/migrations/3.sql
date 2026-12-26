-- Words that lead to a memory although its text does not contain them.
ALTER TABLE memories ADD COLUMN cues TEXT;

DROP TRIGGER memories_indexed;
DROP TRIGGER memories_unindexed;
DROP TABLE memories_fts;
CREATE VIRTUAL TABLE memories_fts USING fts5 (
  text, context, cues,
  content = 'memories', content_rowid = 'seq', tokenize = 'porter unicode61 remove_diacritics 2'
);
INSERT INTO memories_fts (memories_fts) VALUES ('rebuild');
INSERT INTO memories_fts (memories_fts, rank) VALUES ('secure-delete', 1);
-- Cues are guesses, and with more weight they push the best matches of a broad query aside.
INSERT INTO memories_fts (memories_fts, rank) VALUES ('rank', 'bm25(1.0, 0.5, 0.3)');

CREATE TRIGGER memories_indexed AFTER INSERT ON memories BEGIN
  INSERT INTO memories_fts (rowid, text, context, cues) VALUES (new.seq, new.text, new.context, new.cues);
  INSERT INTO usage (seq, used_on) SELECT new.seq, tick FROM clock;
END;
CREATE TRIGGER memories_reindexed AFTER UPDATE OF cues ON memories BEGIN
  INSERT INTO memories_fts (memories_fts, rowid, text, context, cues)
  VALUES ('delete', old.seq, old.text, old.context, old.cues);
  INSERT INTO memories_fts (rowid, text, context, cues) VALUES (new.seq, new.text, new.context, new.cues);
END;
CREATE TRIGGER memories_unindexed AFTER DELETE ON memories BEGIN
  INSERT INTO memories_fts (memories_fts, rowid, text, context, cues)
  VALUES ('delete', old.seq, old.text, old.context, old.cues);
END;

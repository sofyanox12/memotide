-- The id stays the same for good, while the name can be changed.
CREATE TABLE devices (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL UNIQUE
) STRICT, WITHOUT ROWID;

-- Where a memory was stored. Absent if the program was not told.
ALTER TABLE memories ADD COLUMN device TEXT REFERENCES devices (id);

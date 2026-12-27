-- Created again after every migration.

-- Maps a row to a record; status and update time are derived.
DROP VIEW IF EXISTS records;
CREATE VIEW records AS
SELECT seq, id, key, retired_at, json_object(
  'id', id,
  'text', text,
  'kind', kind,
  'source', json_object('uri', source_uri),
  'device', (SELECT name FROM devices WHERE devices.id = memories.device),
  'context', context,
  'cues', cues,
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
DROP VIEW IF EXISTS vitality;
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

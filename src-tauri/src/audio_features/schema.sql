CREATE TABLE IF NOT EXISTS feature_payloads (
  audio_sha TEXT NOT NULL,
  profile TEXT NOT NULL,
  arousal REAL NOT NULL CHECK(arousal BETWEEN 1 AND 9),
  vocal_class INTEGER NOT NULL CHECK(vocal_class BETWEEN 0 AND 2),
  vocal_summary TEXT NOT NULL,
  genre_logits BLOB NOT NULL,
  sections BLOB NOT NULL,
  PRIMARY KEY (audio_sha, profile)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS feature_candidate_range ON feature_payloads(profile, arousal, audio_sha);
CREATE TABLE IF NOT EXISTS feature_tags (
  audio_sha TEXT NOT NULL,
  profile TEXT NOT NULL,
  version TEXT NOT NULL,
  tags TEXT NOT NULL CHECK(json_valid(tags)),
  PRIMARY KEY (audio_sha, profile),
  FOREIGN KEY (audio_sha, profile) REFERENCES feature_payloads(audio_sha, profile) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS feature_links (
  youtube_id TEXT NOT NULL REFERENCES tracks(youtube_id) ON DELETE CASCADE,
  profile TEXT NOT NULL,
  audio_sha TEXT NOT NULL,
  expires INTEGER,
  PRIMARY KEY (youtube_id, profile),
  FOREIGN KEY (audio_sha, profile) REFERENCES feature_payloads(audio_sha, profile)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS feature_link_payload ON feature_links(profile, audio_sha, expires);
CREATE INDEX IF NOT EXISTS feature_link_expiry ON feature_links(expires) WHERE expires IS NOT NULL;
CREATE TABLE IF NOT EXISTS feature_exclusions (
  youtube_id TEXT NOT NULL REFERENCES tracks(youtube_id) ON DELETE CASCADE,
  profile TEXT NOT NULL,
  PRIMARY KEY(youtube_id, profile)
) WITHOUT ROWID;
CREATE TRIGGER IF NOT EXISTS feature_membership_restores_eligibility
AFTER UPDATE OF in_library, removed ON tracks
WHEN new.in_library=1 AND new.removed=0 AND (old.in_library=0 OR old.removed=1) BEGIN
  DELETE FROM feature_exclusions WHERE youtube_id=new.youtube_id;
END;
CREATE TABLE IF NOT EXISTS feature_orphans (
  audio_sha TEXT NOT NULL,
  profile TEXT NOT NULL,
  PRIMARY KEY (audio_sha, profile)
) WITHOUT ROWID;
DROP TRIGGER IF EXISTS feature_link_delete;
DROP TRIGGER IF EXISTS feature_link_replace;
CREATE TRIGGER feature_link_delete AFTER DELETE ON feature_links BEGIN
  INSERT INTO feature_orphans VALUES(old.audio_sha,old.profile) ON CONFLICT(audio_sha,profile) DO NOTHING;
END;
CREATE TRIGGER feature_link_replace AFTER UPDATE OF audio_sha ON feature_links
WHEN old.audio_sha != new.audio_sha BEGIN
  INSERT INTO feature_orphans VALUES(old.audio_sha,old.profile) ON CONFLICT(audio_sha,profile) DO NOTHING;
END;
CREATE TABLE IF NOT EXISTS feature_sources (
  youtube_id TEXT PRIMARY KEY REFERENCES tracks(youtube_id) ON DELETE CASCADE,
  last_interaction INTEGER,
  cache_sha TEXT,
  first_cached INTEGER
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS feature_jobs (
  youtube_id TEXT NOT NULL REFERENCES tracks(youtube_id) ON DELETE CASCADE,
  profile TEXT NOT NULL,
  audio_sha TEXT,
  state TEXT NOT NULL CHECK(state IN ('waiting', 'ready', 'running', 'failed')),
  retry_at INTEGER NOT NULL DEFAULT 0,
  attempts INTEGER NOT NULL DEFAULT 0,
  temporary INTEGER NOT NULL DEFAULT 0,
  tag_only INTEGER NOT NULL DEFAULT 0,
  error TEXT,
  PRIMARY KEY (youtube_id, profile)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS feature_job_ready ON feature_jobs(profile, state, retry_at, youtube_id);
CREATE TABLE IF NOT EXISTS feature_progress (
  youtube_id TEXT NOT NULL,
  profile TEXT NOT NULL,
  audio_sha TEXT NOT NULL,
  backend TEXT NOT NULL,
  chunk_index INTEGER NOT NULL,
  samples INTEGER NOT NULL,
  pooled BLOB NOT NULL,
  PRIMARY KEY(youtube_id, profile, chunk_index),
  FOREIGN KEY(youtube_id, profile) REFERENCES feature_jobs(youtube_id, profile) ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS feature_dirty (
  youtube_id TEXT PRIMARY KEY REFERENCES tracks(youtube_id) ON DELETE CASCADE,
  membership_lost INTEGER
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS feature_scan (
  singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
  profile TEXT NOT NULL,
  cursor TEXT NOT NULL DEFAULT '',
  manual INTEGER NOT NULL DEFAULT 0,
  finished INTEGER NOT NULL DEFAULT 0
);

-- Replace legacy triggers on existing catalogues. A parent UPSERT's update
-- branch can override a trigger's INSERT OR IGNORE. Use a targeted DO NOTHING
-- to keep the pending notification (including its membership loss timestamp).
DROP TRIGGER IF EXISTS feature_membership_insert;
DROP TRIGGER IF EXISTS feature_source_insert;
DROP TRIGGER IF EXISTS feature_asset_insert;
DROP TRIGGER IF EXISTS feature_asset_change;
DROP TRIGGER IF EXISTS feature_asset_delete;

CREATE TRIGGER feature_membership_insert AFTER INSERT ON tracks
WHEN new.in_library = 1 AND new.removed = 0 BEGIN
  INSERT INTO feature_dirty(youtube_id) VALUES(new.youtube_id)
  ON CONFLICT(youtube_id) DO NOTHING;
END;
CREATE TRIGGER feature_source_insert AFTER INSERT ON tracks
WHEN EXISTS(SELECT 1 FROM assets WHERE youtube_id=new.youtube_id) BEGIN
  INSERT INTO feature_dirty(youtube_id) VALUES(new.youtube_id)
  ON CONFLICT(youtube_id) DO NOTHING;
END;
CREATE TRIGGER IF NOT EXISTS feature_membership_change AFTER UPDATE OF in_library, removed ON tracks
WHEN (old.in_library = 1 AND old.removed = 0) != (new.in_library = 1 AND new.removed = 0) BEGIN
  INSERT INTO feature_dirty(youtube_id,membership_lost) VALUES(
    new.youtube_id, CASE WHEN new.in_library = 0 OR new.removed = 1 THEN unixepoch()*1000 END
  ) ON CONFLICT(youtube_id) DO UPDATE SET membership_lost=excluded.membership_lost;
END;
CREATE TRIGGER IF NOT EXISTS feature_collection_remove AFTER UPDATE OF removed ON tracks
WHEN new.removed=1 AND old.removed=0 BEGIN
  DELETE FROM feature_jobs WHERE youtube_id=new.youtube_id;
  DELETE FROM feature_links WHERE youtube_id=new.youtube_id;
  DELETE FROM feature_sources WHERE youtube_id=new.youtube_id;
END;
CREATE TRIGGER feature_asset_insert AFTER INSERT ON assets BEGIN
  INSERT INTO feature_dirty(youtube_id) SELECT new.youtube_id WHERE EXISTS(
    SELECT 1 FROM tracks WHERE youtube_id=new.youtube_id
  ) ON CONFLICT(youtube_id) DO NOTHING;
END;
CREATE TRIGGER feature_asset_change AFTER UPDATE OF json ON assets
WHEN json_extract(old.json,'$.sha256') IS NOT json_extract(new.json,'$.sha256')
     OR old.pinned != new.pinned BEGIN
  INSERT INTO feature_dirty(youtube_id) SELECT new.youtube_id WHERE EXISTS(
    SELECT 1 FROM tracks WHERE youtube_id=new.youtube_id
  ) ON CONFLICT(youtube_id) DO NOTHING;
END;
CREATE TRIGGER feature_asset_delete AFTER DELETE ON assets BEGIN
  INSERT INTO feature_dirty(youtube_id) SELECT old.youtube_id WHERE EXISTS(
    SELECT 1 FROM tracks WHERE youtube_id=old.youtube_id
  ) ON CONFLICT(youtube_id) DO NOTHING;
END;

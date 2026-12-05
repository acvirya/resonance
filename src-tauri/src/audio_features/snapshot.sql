CREATE TABLE feature_links (
    youtube_id TEXT NOT NULL, profile TEXT NOT NULL, audio_sha TEXT NOT NULL, expires INTEGER,
    PRIMARY KEY (youtube_id, profile)
) WITHOUT ROWID;
INSERT INTO feature_links
    SELECT youtube_id, profile, audio_sha, expires FROM source.feature_links
    WHERE expires IS NULL OR expires > CAST(unixepoch('subsec') * 1000 AS INTEGER);
CREATE INDEX feature_link_payload ON feature_links(audio_sha, profile);

CREATE TABLE feature_payloads (
    audio_sha TEXT NOT NULL, profile TEXT NOT NULL, arousal REAL NOT NULL, vocal_class INTEGER NOT NULL,
    vocal_summary TEXT NOT NULL, genre_logits BLOB NOT NULL, sections BLOB NOT NULL,
    PRIMARY KEY (audio_sha, profile)
) WITHOUT ROWID;
INSERT INTO feature_payloads
    SELECT audio_sha, profile, arousal, vocal_class, vocal_summary, genre_logits, sections
    FROM source.feature_payloads AS p WHERE EXISTS (
        SELECT 1 FROM feature_links AS l WHERE l.audio_sha = p.audio_sha AND l.profile = p.profile
    );

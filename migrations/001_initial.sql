CREATE TABLE IF NOT EXISTS records (
 id text PRIMARY KEY,
 payload bytea NOT NULL,
 updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE IF NOT EXISTS audit (
 seq bigserial PRIMARY KEY, at bigint NOT NULL, actor text NOT NULL,
 action text NOT NULL, server text NOT NULL, detail text NOT NULL
);
CREATE INDEX IF NOT EXISTS audit_time ON audit(at DESC);

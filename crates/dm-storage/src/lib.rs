//! SQLite WAL persistence repository plus optional `rustyfiles` `hyperdownload-history.json` sync.

pub mod rf_history;

use std::path::{Path, PathBuf};
use std::str::FromStr;

use chrono::{DateTime, Utc};
use dm_core::{
    DownloadItem, DownloadStatus, FileCategory, HEATMAP_BUCKETS, HostRule, PieceOrder,
    PostProcessOptions, RowDisplayCache, SpeedRingBuffer,
};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::{Row, SqlitePool};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Clone)]
pub struct Storage {
    pool: SqlitePool,
}

impl Storage {
    /// Opens (or creates) the SQLite database in WAL mode and applies embedded migrations.
    pub async fn open(db_path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = db_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let opts = SqliteConnectOptions::from_str(&format!("sqlite://{}", db_path.display()))?
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .busy_timeout(std::time::Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(opts)
            .await?;
        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    /// Inserts or updates a download item.
    pub async fn upsert_download(&self, item: &DownloadItem) -> Result<(), StorageError> {
        let headers_json = serde_json::to_string(&item.headers)?;
        let sha_flag: Option<i64> = item.sha256_verified.map(i64::from);
        sqlx::query(
            r#"
            INSERT INTO downloads (
                id, gid, name, url, dir, out_name, status, category,
                total_bytes, completed_bytes, max_connections, error_message,
                sha256_verified, referer, user_agent, headers_json,
                shrink_in_place, auto_extract, verify_sha256, expected_sha256,
                is_torrent, created_at, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23)
            ON CONFLICT(id) DO UPDATE SET
                gid = excluded.gid,
                name = excluded.name,
                url = excluded.url,
                dir = excluded.dir,
                out_name = excluded.out_name,
                status = excluded.status,
                category = excluded.category,
                total_bytes = excluded.total_bytes,
                completed_bytes = excluded.completed_bytes,
                max_connections = excluded.max_connections,
                error_message = excluded.error_message,
                sha256_verified = excluded.sha256_verified,
                referer = excluded.referer,
                user_agent = excluded.user_agent,
                headers_json = excluded.headers_json,
                shrink_in_place = excluded.shrink_in_place,
                auto_extract = excluded.auto_extract,
                verify_sha256 = excluded.verify_sha256,
                expected_sha256 = excluded.expected_sha256,
                is_torrent = excluded.is_torrent,
                updated_at = excluded.updated_at
            "#,
        )
        .bind(&item.id)
        .bind(&item.gid)
        .bind(&item.name)
        .bind(&item.url)
        .bind(item.dir.display().to_string())
        .bind(&item.out)
        .bind(item.status.as_str())
        .bind(category_db(item.category))
        .bind(item.total_bytes as i64)
        .bind(item.completed_bytes as i64)
        .bind(i64::from(item.max_connections))
        .bind(&item.error_message)
        .bind(sha_flag)
        .bind(&item.referer)
        .bind(&item.user_agent)
        .bind(headers_json)
        .bind(i64::from(item.post_process.shrink_in_place))
        .bind(i64::from(item.post_process.auto_extract))
        .bind(i64::from(item.post_process.verify_sha256))
        .bind(&item.post_process.expected_sha256)
        .bind(i64::from(item.is_torrent))
        .bind(item.created_at.to_rfc3339())
        .bind(item.updated_at.to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_downloads(&self) -> Result<Vec<DownloadItem>, StorageError> {
        let rows = sqlx::query("SELECT * FROM downloads ORDER BY updated_at DESC")
            .fetch_all(&self.pool)
            .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let headers_json: String = row.get("headers_json");
            let headers: Vec<String> = serde_json::from_str(&headers_json).unwrap_or_default();
            let status = DownloadStatus::from_db(row.get::<String, _>("status").as_str());
            let category = FileCategory::from_db(row.get::<String, _>("category").as_str());
            let created_at = row
                .get::<String, _>("created_at")
                .parse::<DateTime<Utc>>()
                .unwrap_or_else(|_| Utc::now());
            let updated_at = row
                .get::<String, _>("updated_at")
                .parse::<DateTime<Utc>>()
                .unwrap_or_else(|_| Utc::now());
            let mut heatmap = vec![0.0; HEATMAP_BUCKETS];
            if status == DownloadStatus::Complete {
                heatmap.fill(1.0);
            }
            out.push(DownloadItem {
                id: row.get("id"),
                gid: row.get("gid"),
                name: row.get("name"),
                url: row.get("url"),
                dir: PathBuf::from(row.get::<String, _>("dir")),
                out: row.get("out_name"),
                status,
                category,
                total_bytes: row.get::<i64, _>("total_bytes").max(0) as u64,
                completed_bytes: row.get::<i64, _>("completed_bytes").max(0) as u64,
                speed_bps: 0,
                upload_bps: 0,
                connections: 0,
                max_connections: row.get::<i64, _>("max_connections").clamp(1, 16) as u32,
                error_message: row.get("error_message"),
                sha256_verified: row.get::<Option<i64>, _>("sha256_verified").map(|v| v != 0),
                referer: row.get("referer"),
                user_agent: row.get("user_agent"),
                headers,
                post_process: PostProcessOptions {
                    shrink_in_place: row.get::<i64, _>("shrink_in_place") != 0,
                    auto_extract: row.get::<i64, _>("auto_extract") != 0,
                    verify_sha256: row.get::<i64, _>("verify_sha256") != 0,
                    expected_sha256: row.get("expected_sha256"),
                },
                heatmap,
                segments: Vec::new(),
                speed_history: SpeedRingBuffer::new(),
                is_torrent: row.get::<i64, _>("is_torrent") != 0,
                is_seeding: false,
                uploaded_bytes: 0,
                seed_ratio: 0.0,
                piece_order: PieceOrder::SwarmRandom,
                sequential_queue: Vec::new(),
                display: RowDisplayCache::default(),
                created_at,
                updated_at,
            });
        }
        Ok(out)
    }

    /// Marks an item as `link_expired` while preserving its partial file and `.aria2` sidecar.
    pub async fn mark_link_expired(&self, id: &str, message: &str) -> Result<(), StorageError> {
        sqlx::query("UPDATE downloads SET status = 'link_expired', error_message = ?1, updated_at = ?2 WHERE id = ?3")
            .bind(message)
            .bind(Utc::now().to_rfc3339())
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Records a newly swapped URL and GID for an expired download.
    pub async fn update_after_hot_swap(
        &self,
        id: &str,
        new_url: &str,
        new_gid: &str,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "UPDATE downloads SET url = ?1, gid = ?2, status = 'active', error_message = NULL, updated_at = ?3 WHERE id = ?4",
        )
        .bind(new_url)
        .bind(new_gid)
        .bind(Utc::now().to_rfc3339())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Persists updated per-download post-processing toggles.
    pub async fn update_post_process(
        &self,
        id: &str,
        opts: &PostProcessOptions,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "UPDATE downloads SET shrink_in_place = ?1, auto_extract = ?2, verify_sha256 = ?3, expected_sha256 = ?4, updated_at = ?5 WHERE id = ?6",
        )
        .bind(i64::from(opts.shrink_in_place))
        .bind(i64::from(opts.auto_extract))
        .bind(i64::from(opts.verify_sha256))
        .bind(&opts.expected_sha256)
        .bind(Utc::now().to_rfc3339())
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Deletes a download row from SQLite (files on disk are left untouched).
    pub async fn delete_download(&self, id: &str) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM downloads WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn upsert_host_rule(&self, rule: &HostRule) -> Result<(), StorageError> {
        let headers_json = serde_json::to_string(&rule.extra_headers)?;
        sqlx::query(
            r#"
            INSERT INTO host_rules (host, max_connections, user_agent, referer, cookies, extra_headers_json)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(host) DO UPDATE SET
                max_connections = excluded.max_connections,
                user_agent = excluded.user_agent,
                referer = excluded.referer,
                cookies = excluded.cookies,
                extra_headers_json = excluded.extra_headers_json
            "#,
        )
        .bind(&rule.host)
        .bind(i64::from(rule.max_connections.clamp(1, 16)))
        .bind(&rule.user_agent)
        .bind(&rule.referer)
        .bind(&rule.cookies)
        .bind(headers_json)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_host_rule(&self, host: &str) -> Result<Option<HostRule>, StorageError> {
        let row = sqlx::query("SELECT * FROM host_rules WHERE host = ?1")
            .bind(host)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| {
            let headers_json: String = r.get("extra_headers_json");
            HostRule {
                host: r.get("host"),
                max_connections: r.get::<i64, _>("max_connections").clamp(1, 16) as u32,
                user_agent: r.get("user_agent"),
                referer: r.get("referer"),
                cookies: r.get("cookies"),
                extra_headers: serde_json::from_str(&headers_json).unwrap_or_default(),
            }
        }))
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_setting(&self, key: &str) -> Result<Option<String>, StorageError> {
        let row = sqlx::query("SELECT value FROM settings WHERE key = ?1")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.get("value")))
    }
}

fn category_db(cat: FileCategory) -> &'static str {
    match cat {
        FileCategory::Archives => "archives",
        FileCategory::Media => "media",
        FileCategory::Software => "software",
        FileCategory::Other => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn round_trips_download_and_hot_swap_state() {
        let tmp = tempfile::tempdir().unwrap();
        let store = Storage::open(&tmp.path().join("slipstream.db")).await.unwrap();
        let mut item = DownloadItem::new_queued(
            "id-1".into(),
            "https://cdn.example.com/old?sig=1".into(),
            tmp.path().to_path_buf(),
            "archive.zip".into(),
            FileCategory::Archives,
            16,
        );
        item.gid = Some("gid-old".into());
        store.upsert_download(&item).await.unwrap();

        store.mark_link_expired("id-1", "HTTP 403").await.unwrap();
        let list = store.list_downloads().await.unwrap();
        assert_eq!(list[0].status, DownloadStatus::LinkExpired);

        store
            .update_after_hot_swap("id-1", "https://cdn.example.com/new?sig=2", "gid-new")
            .await
            .unwrap();
        let list = store.list_downloads().await.unwrap();
        assert_eq!(list[0].status, DownloadStatus::Active);
        assert_eq!(list[0].gid.as_deref(), Some("gid-new"));
        assert_eq!(list[0].url, "https://cdn.example.com/new?sig=2");
    }
}

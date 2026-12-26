//! Minimal i18n table honoring `rustyfiles`'s `--lang` / `look.json` `language` code,
//! with English as the guaranteed fallback (`docs/addons.md`).

/// Supported UI locales.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Locale {
    #[default]
    En,
    Tr,
    De,
}

impl Locale {
    pub fn from_code(code: &str) -> Self {
        let primary = code.trim().to_ascii_lowercase();
        let lang = primary.split(['-', '_']).next().unwrap_or("en");
        match lang {
            "tr" => Self::Tr,
            "de" => Self::De,
            _ => Self::En,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Tr => "tr",
            Self::De => "de",
        }
    }
}

/// Translated UI strings used across the GPUI shell.
#[derive(Clone, Copy, Debug)]
pub struct Strings {
    pub all_downloads: &'static str,
    pub queues: &'static str,
    pub all: &'static str,
    pub active: &'static str,
    pub paused: &'static str,
    pub done: &'static str,
    pub failed: &'static str,
    pub types: &'static str,
    pub archives: &'static str,
    pub media: &'static str,
    pub software: &'static str,
    pub other: &'static str,
    pub drives: &'static str,
    pub inspector: &'static str,
    pub search_or_paste: &'static str,
    pub link_expired: &'static str,
    pub hot_swap_url: &'static str,
    pub speed_graph: &'static str,
    pub chunk_heatmap: &'static str,
    pub post_download: &'static str,
    pub shrink_in_place: &'static str,
    pub verify_sha256: &'static str,
    pub sleep_blocked: &'static str,
    pub sleep_normal: &'static str,
    pub add_download: &'static str,
    pub pause: &'static str,
    pub resume: &'static str,
    pub cancel: &'static str,
    pub open_folder: &'static str,
    pub empty_downloads: &'static str,
    pub limit: &'static str,
    pub unlimited: &'static str,
    pub free: &'static str,
}

impl Strings {
    pub fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::En => Self {
                all_downloads: "All Downloads",
                queues: "QUEUES",
                all: "All",
                active: "Active",
                paused: "Paused",
                done: "Done",
                failed: "Failed",
                types: "TYPES",
                archives: "Archives",
                media: "Media",
                software: "Software",
                other: "Other",
                drives: "DRIVES",
                inspector: "INSPECTOR",
                search_or_paste: "Search / Paste URL (Ctrl+K)",
                link_expired: "Link Expired",
                hot_swap_url: "Hot-Swap URL",
                speed_graph: "Live Speed Graph",
                chunk_heatmap: "64-Bucket Chunk Heatmap",
                post_download: "Post-Download",
                shrink_in_place: "Shrink-in-place ZIP",
                verify_sha256: "Verify SHA-256",
                sleep_blocked: "Sleep Blocked",
                sleep_normal: "Sleep Normal",
                add_download: "Add Download",
                pause: "Pause",
                resume: "Resume",
                cancel: "Cancel",
                open_folder: "Open Folder",
                empty_downloads: "No downloads yet. Press Ctrl+K to paste a URL.",
                limit: "Limit",
                unlimited: "∞",
                free: "free",
            },
            Locale::Tr => Self {
                all_downloads: "Tüm İndirmeler",
                queues: "KUYRUKLAR",
                all: "Tümü",
                active: "Etkin",
                paused: "Duraklatılan",
                done: "Biten",
                failed: "Hatalı",
                types: "TÜRLER",
                archives: "Arşivler",
                media: "Medya",
                software: "Yazılım",
                other: "Diğer",
                drives: "SÜRÜCÜLER",
                inspector: "DENETÇİ",
                search_or_paste: "Ara / Bağlantı yapıştır (Ctrl+K)",
                link_expired: "Bağlantı Süresi Doldu",
                hot_swap_url: "Bağlantıyı Yenile",
                speed_graph: "Canlı Hız Grafiği",
                chunk_heatmap: "64 Parça Isı Haritası",
                post_download: "İndirme Sonrası",
                shrink_in_place: "Yerinde küçülterek aç",
                verify_sha256: "SHA-256 doğrula",
                sleep_blocked: "Uyku Engellendi",
                sleep_normal: "Uyku Normal",
                add_download: "İndirme Ekle",
                pause: "Duraklat",
                resume: "Sürdür",
                cancel: "İptal",
                open_folder: "Klasörü Aç",
                empty_downloads: "Henüz indirme yok. Bağlantı eklemek için Ctrl+K'ye basın.",
                limit: "Sınır",
                unlimited: "∞",
                free: "boş",
            },
            Locale::De => Self {
                all_downloads: "Alle Downloads",
                queues: "WARTESCHLANGEN",
                all: "Alle",
                active: "Aktiv",
                paused: "Pausiert",
                done: "Fertig",
                failed: "Fehlgeschlagen",
                types: "TYPEN",
                archives: "Archive",
                media: "Medien",
                software: "Software",
                other: "Sonstige",
                drives: "LAUFWERKE",
                inspector: "INSPEKTOR",
                search_or_paste: "Suchen / URL einfügen (Ctrl+K)",
                link_expired: "Link abgelaufen",
                hot_swap_url: "URL ersetzen",
                speed_graph: "Live-Geschwindigkeit",
                chunk_heatmap: "64-Segment-Heatmap",
                post_download: "Nach dem Download",
                shrink_in_place: "ZIP direkt entpacken",
                verify_sha256: "SHA-256 prüfen",
                sleep_blocked: "Ruhezustand blockiert",
                sleep_normal: "Ruhezustand normal",
                add_download: "Download hinzufügen",
                pause: "Pause",
                resume: "Fortsetzen",
                cancel: "Abbrechen",
                open_folder: "Ordner öffnen",
                empty_downloads: "Noch keine Downloads. Ctrl+K drücken, um eine URL einzufügen.",
                limit: "Limit",
                unlimited: "∞",
                free: "frei",
            },
        }
    }
}

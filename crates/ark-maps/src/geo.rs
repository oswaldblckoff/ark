use std::fmt;
use std::path::Path;
use std::sync::Mutex;

use ark_formats::NormalizedDocument;
use ark_types::{ArkError, PackageId};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeoOrigin {
    SourceExtracted,
    UserPinned,
}

impl GeoOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SourceExtracted => "source_extracted",
            Self::UserPinned => "user_pinned",
        }
    }

    fn from_db(raw: &str) -> Self {
        match raw {
            "user_pinned" => Self::UserPinned,
            _ => Self::SourceExtracted,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeoPin {
    pub pin_id: i64,
    pub package_id: PackageId,
    pub entry_path: String,
    pub title: String,
    pub lat: f64,
    pub lon: f64,
    pub origin: GeoOrigin,
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NearbyGeoHit {
    pub pin: GeoPin,
    pub distance_km: f64,
}

fn validate_coords(lat: f64, lon: f64) -> Result<(), ArkError> {
    if !lat.is_finite()
        || !lon.is_finite()
        || !(-90.0..=90.0).contains(&lat)
        || !(-180.0..=180.0).contains(&lon)
    {
        return Err(ArkError::InvalidManifest(format!(
            "geographic coordinates ({lat}, {lon}) out of valid WGS84 bounds"
        )));
    }
    Ok(())
}

/// Extracts `geo:<lat>,<lon>` URI references and `[geo: <lat>, <lon>]` coordinates embedded
/// inside encyclopaedia articles or Personal Vault Markdown notes.
pub fn extract_geo_tags(text: &str) -> Vec<(f64, f64)> {
    let mut coords = Vec::new();
    let lower = text.to_ascii_lowercase();
    let mut cursor = 0usize;

    while let Some(rel) = lower[cursor..].find("geo:") {
        let start = cursor + rel + 4;
        cursor = start;
        let rest = text[start..].trim_start();
        let end = rest
            .find(|c: char| !(c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | ',' | ' ')))
            .unwrap_or(rest.len());
        let candidate = &rest[..end];
        if let Some((lat_s, lon_s)) = candidate.split_once(',')
            && let (Ok(lat), Ok(lon)) = (lat_s.trim().parse::<f64>(), lon_s.trim().parse::<f64>())
            && validate_coords(lat, lon).is_ok()
            && !coords
                .iter()
                .any(|(a, b): &(f64, f64)| (a - lat).abs() < 1e-5 && (b - lon).abs() < 1e-5)
        {
            coords.push((lat, lon));
        }
    }
    coords
}

fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    const EARTH_RADIUS_KM: f64 = 6371.0;
    let d_lat = (lat2 - lat1).to_radians();
    let d_lon = (lon2 - lon1).to_radians();
    let r_lat1 = lat1.to_radians();
    let r_lat2 = lat2.to_radians();

    let a = (d_lat / 2.0).sin().powi(2) + r_lat1.cos() * r_lat2.cos() * (d_lon / 2.0).sin().powi(2);
    let c = 2.0 * a.sqrt().atan2((1.0 - a).sqrt());
    EARTH_RADIUS_KM * c
}

/// Two-way spatial index linking WGS84 map coordinates (`lat`, `lon`) to ARK documents and personal notes.
pub struct GeoKnowledgeStore {
    conn: Mutex<Connection>,
}

impl fmt::Debug for GeoKnowledgeStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GeoKnowledgeStore").finish()
    }
}

impl GeoKnowledgeStore {
    pub fn open_in_memory() -> Result<Self, ArkError> {
        let conn = Connection::open_in_memory()
            .map_err(|e| ArkError::CatalogFailure(format!("geo sqlite open failed: {e}")))?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_file(db_path: impl AsRef<Path>) -> Result<Self, ArkError> {
        if let Some(parent) = db_path.as_ref().parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(db_path.as_ref())
            .map_err(|e| ArkError::CatalogFailure(format!("geo sqlite open failed: {e}")))?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("geo sqlite mutex poisoned".into()))?;
        guard
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;

                 CREATE TABLE IF NOT EXISTS geo_pins (
                     pin_id INTEGER PRIMARY KEY AUTOINCREMENT,
                     package_id TEXT NOT NULL,
                     entry_path TEXT NOT NULL,
                     title TEXT NOT NULL,
                     lat REAL NOT NULL,
                     lon REAL NOT NULL,
                     origin TEXT NOT NULL,
                     label TEXT,
                     UNIQUE(package_id, entry_path, lat, lon, origin)
                 );

                 CREATE INDEX IF NOT EXISTS idx_geo_lat_lon ON geo_pins(lat, lon);
                 CREATE INDEX IF NOT EXISTS idx_geo_doc ON geo_pins(package_id, entry_path);",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("geo schema init failed: {e}")))?;
        Ok(())
    }

    pub fn add_user_pin(
        &self,
        package_id: &PackageId,
        entry_path: &str,
        title: &str,
        lat: f64,
        lon: f64,
        label: Option<&str>,
    ) -> Result<GeoPin, ArkError> {
        validate_coords(lat, lon)?;
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("geo sqlite mutex poisoned".into()))?;
        guard
            .execute(
                "INSERT INTO geo_pins (package_id, entry_path, title, lat, lon, origin, label)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'user_pinned', ?6)
                 ON CONFLICT(package_id, entry_path, lat, lon, origin) DO UPDATE SET
                    title = excluded.title,
                    label = excluded.label",
                params![package_id.as_str(), entry_path, title, lat, lon, label],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("add_user_pin failed: {e}")))?;

        let pin_id = guard.last_insert_rowid();
        Ok(GeoPin {
            pin_id,
            package_id: package_id.clone(),
            entry_path: entry_path.to_owned(),
            title: title.to_owned(),
            lat,
            lon,
            origin: GeoOrigin::UserPinned,
            label: label.map(str::to_owned),
        })
    }

    pub fn ingest_document_coordinates(&self, doc: &NormalizedDocument) -> Result<usize, ArkError> {
        let extracted = extract_geo_tags(&doc.safe_html);
        if extracted.is_empty() {
            return Ok(0);
        }
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("geo sqlite mutex poisoned".into()))?;
        let mut added = 0usize;
        for (lat, lon) in extracted {
            added += guard
                .execute(
                    "INSERT OR IGNORE INTO geo_pins (package_id, entry_path, title, lat, lon, origin, label)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'source_extracted', NULL)",
                    params![doc.package_id.as_str(), doc.entry_path, doc.title, lat, lon],
                )
                .map_err(|e| ArkError::CatalogFailure(format!("ingest geo pin failed: {e}")))?;
        }
        Ok(added)
    }

    pub fn pins_for_document(
        &self,
        package_id: &PackageId,
        entry_path: &str,
    ) -> Result<Vec<GeoPin>, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("geo sqlite mutex poisoned".into()))?;
        let mut stmt = guard
            .prepare(
                "SELECT pin_id, package_id, entry_path, title, lat, lon, origin, label
                 FROM geo_pins
                 WHERE package_id = ?1 AND entry_path = ?2",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("pins_for_document failed: {e}")))?;

        let rows = stmt
            .query_map(params![package_id.as_str(), entry_path], Self::map_row)
            .map_err(|e| ArkError::CatalogFailure(format!("pins query failed: {e}")))?;
        Ok(rows.filter_map(Result::ok).flatten().collect())
    }

    pub fn query_bounding_box(
        &self,
        min_lat: f64,
        min_lon: f64,
        max_lat: f64,
        max_lon: f64,
        limit: usize,
    ) -> Result<Vec<GeoPin>, ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("geo sqlite mutex poisoned".into()))?;
        let mut stmt = guard
            .prepare(
                "SELECT pin_id, package_id, entry_path, title, lat, lon, origin, label
                 FROM geo_pins
                 WHERE lat BETWEEN ?1 AND ?2 AND lon BETWEEN ?3 AND ?4
                 LIMIT ?5",
            )
            .map_err(|e| ArkError::CatalogFailure(format!("bbox query prepare failed: {e}")))?;

        let rows = stmt
            .query_map(
                params![
                    min_lat,
                    max_lat,
                    min_lon,
                    max_lon,
                    i64::try_from(limit.min(500)).unwrap_or(500),
                ],
                Self::map_row,
            )
            .map_err(|e| ArkError::CatalogFailure(format!("bbox query failed: {e}")))?;
        Ok(rows.filter_map(Result::ok).flatten().collect())
    }

    pub fn query_near_point(
        &self,
        lat: f64,
        lon: f64,
        radius_km: f64,
        limit: usize,
    ) -> Result<Vec<NearbyGeoHit>, ArkError> {
        validate_coords(lat, lon)?;
        let deg_lat = (radius_km / 110.574).max(0.01);
        let cos_lat = lat.to_radians().cos().abs().max(0.05);
        let deg_lon = (radius_km / (111.320 * cos_lat)).max(0.01);

        let candidates = self.query_bounding_box(
            (lat - deg_lat).max(-90.0),
            (lon - deg_lon).max(-180.0),
            (lat + deg_lat).min(90.0),
            (lon + deg_lon).min(180.0),
            500,
        )?;

        let mut hits: Vec<NearbyGeoHit> = candidates
            .into_iter()
            .filter_map(|pin| {
                let d = haversine_km(lat, lon, pin.lat, pin.lon);
                if d <= radius_km {
                    Some(NearbyGeoHit {
                        pin,
                        distance_km: d,
                    })
                } else {
                    None
                }
            })
            .collect();

        hits.sort_by(|a, b| a.distance_km.total_cmp(&b.distance_km));
        hits.truncate(limit.min(100));
        Ok(hits)
    }

    pub fn remove_package_pins(&self, package_id: &PackageId) -> Result<(), ArkError> {
        let guard = self
            .conn
            .lock()
            .map_err(|_| ArkError::CatalogFailure("geo sqlite mutex poisoned".into()))?;
        guard
            .execute(
                "DELETE FROM geo_pins WHERE package_id = ?1 AND origin = 'source_extracted'",
                params![package_id.as_str()],
            )
            .map_err(|e| ArkError::CatalogFailure(format!("remove_package_pins failed: {e}")))?;
        Ok(())
    }

    fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<GeoPin>> {
        let pin_id: i64 = row.get(0)?;
        let pkg_s: String = row.get(1)?;
        let entry_path: String = row.get(2)?;
        let title: String = row.get(3)?;
        let lat: f64 = row.get(4)?;
        let lon: f64 = row.get(5)?;
        let origin_s: String = row.get(6)?;
        let label: Option<String> = row.get(7)?;

        Ok(PackageId::parse(pkg_s).ok().map(|package_id| GeoPin {
            pin_id,
            package_id,
            entry_path,
            title,
            lat,
            lon,
            origin: GeoOrigin::from_db(&origin_s),
            label,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_geo_tags_and_queries_haversine_radius() {
        let tags =
            extract_geo_tags("<p>Coordinates: geo:51.4769,0.0005 and [geo: 51.5074, -0.1278]</p>");
        assert_eq!(tags.len(), 2);

        let store = GeoKnowledgeStore::open_in_memory().expect("open geo store");
        let pkg = PackageId::parse("kiwix.wikipedia.en").expect("pkg");
        store
            .add_user_pin(
                &pkg,
                "A/Greenwich",
                "Royal Observatory Greenwich",
                51.4769,
                0.0005,
                Some("Prime Meridian"),
            )
            .expect("pin Greenwich");
        store
            .add_user_pin(&pkg, "A/Paris", "Paris", 48.8566, 2.3522, None)
            .expect("pin Paris");

        let nearby = store
            .query_near_point(51.4769, 0.0005, 25.0, 10)
            .expect("search within 25km");
        assert_eq!(nearby.len(), 1);
        assert_eq!(nearby[0].pin.title, "Royal Observatory Greenwich");
    }
}

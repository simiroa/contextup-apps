//! Weather & Air Quality powered by Open-Meteo (free, HTTPS, no API key required)
//! with IP geolocation fallback and manual city search.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::settings::SavedLocation;

#[derive(Debug, Clone, Serialize)]
pub struct GeoCandidate {
    pub name: String,
    pub admin1: String,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HourlyPoint {
    pub time: String,
    pub temp_c: f64,
    pub weather_code: i32,
    pub precip_prob: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct DailyPoint {
    pub date: String,
    pub weather_code: i32,
    pub temp_max: f64,
    pub temp_min: f64,
    pub precip_prob_max: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct WeatherAlert {
    pub level: String, // "warning" | "danger"
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WeatherSnapshot {
    pub location: SavedLocation,
    pub temp_c: f64,
    pub feels_like_c: f64,
    pub humidity: i32,
    pub wind_ms: f64,
    pub weather_code: i32,
    pub pm10: Option<f64>,
    pub pm2_5: Option<f64>,
    pub us_aqi: Option<i32>,
    pub alerts: Vec<WeatherAlert>,
    pub hourly: Vec<HourlyPoint>,
    pub daily: Vec<DailyPoint>,
    pub fetched_epoch_s: u64,
}

fn http_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .into()
}

fn get_json_value(url: &str) -> Result<serde_json::Value, String> {
    let agent = http_agent();
    let mut resp = agent
        .get(url)
        .header("User-Agent", "ContextUp-MonitorWidget/2.0")
        .call()
        .map_err(|e| format!("HTTP request failed: {e}"))?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Failed to read response: {e}"))?;
    serde_json::from_str(&body).map_err(|e| format!("Invalid JSON: {e}"))
}

pub fn detect_ip_location() -> Result<SavedLocation, String> {
    if let Ok(v) = get_json_value("https://ipwho.is/") {
        if v["success"].as_bool() == Some(true) {
            if let (Some(lat), Some(lon)) = (v["latitude"].as_f64(), v["longitude"].as_f64()) {
                let city = v["city"].as_str().unwrap_or("");
                let region = v["region"].as_str().unwrap_or("");
                let name = if !city.is_empty() {
                    city.to_string()
                } else if !region.is_empty() {
                    region.to_string()
                } else {
                    "Current Location".into()
                };
                return Ok(SavedLocation { name, lat, lon, manual: false });
            }
        }
    }

    if let Ok(v) = get_json_value("http://ip-api.com/json/?fields=status,city,lat,lon") {
        if v["status"].as_str() == Some("success") {
            if let (Some(lat), Some(lon)) = (v["lat"].as_f64(), v["lon"].as_f64()) {
                let name = v["city"].as_str().unwrap_or("Current Location").to_string();
                return Ok(SavedLocation { name, lat, lon, manual: false });
            }
        }
    }

    // Fallback to Seoul if offline/blocked
    Ok(SavedLocation {
        name: "Seoul".into(),
        lat: 37.5665,
        lon: 126.9780,
        manual: false,
    })
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else if *b == b' ' {
            out.push_str("%20");
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn search_cities(query: &str, is_korean: bool) -> Result<Vec<GeoCandidate>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let lang = if is_korean { "ko" } else { "en" };
    let url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=8&language={}&format=json",
        url_encode(q),
        lang
    );
    let v = get_json_value(&url)?;
    let Some(arr) = v["results"].as_array() else {
        return Ok(Vec::new());
    };
    Ok(arr
        .iter()
        .filter_map(|item| {
            Some(GeoCandidate {
                name: item["name"].as_str()?.to_string(),
                admin1: item["admin1"].as_str().unwrap_or("").to_string(),
                country: item["country"].as_str().unwrap_or("").to_string(),
                lat: item["latitude"].as_f64()?,
                lon: item["longitude"].as_f64()?,
            })
        })
        .collect())
}

#[derive(Deserialize)]
struct ForecastResp {
    current: ForecastCurrent,
    hourly: ForecastHourly,
    daily: ForecastDaily,
}

#[derive(Deserialize)]
struct ForecastCurrent {
    time: String,
    temperature_2m: f64,
    relative_humidity_2m: i32,
    apparent_temperature: f64,
    weather_code: i32,
    wind_speed_10m: f64,
}

#[derive(Deserialize)]
struct ForecastHourly {
    time: Vec<String>,
    temperature_2m: Vec<f64>,
    weather_code: Vec<i32>,
    #[serde(default)]
    precipitation_probability: Vec<Option<i32>>,
}

#[derive(Deserialize)]
struct ForecastDaily {
    time: Vec<String>,
    weather_code: Vec<i32>,
    temperature_2m_max: Vec<f64>,
    temperature_2m_min: Vec<f64>,
    #[serde(default)]
    precipitation_probability_max: Vec<Option<i32>>,
}

pub fn fetch_weather(location: SavedLocation, is_korean: bool) -> Result<WeatherSnapshot, String> {
    let forecast_url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}\
         &current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m\
         &hourly=temperature_2m,weather_code,precipitation_probability\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max\
         &wind_speed_unit=ms&timezone=auto&forecast_days=7",
        location.lat, location.lon
    );
    let raw = get_json_value(&forecast_url)?;
    let fc: ForecastResp = serde_json::from_value(raw).map_err(|e| format!("Forecast parse error: {e}"))?;

    // Air quality (best-effort; do not fail weather if AQ endpoint is momentarily unavailable)
    let aq_url = format!(
        "https://air-quality-api.open-meteo.com/v1/air-quality?latitude={:.4}&longitude={:.4}&current=pm10,pm2_5,us_aqi",
        location.lat, location.lon
    );
    let (pm10, pm2_5, us_aqi) = match get_json_value(&aq_url) {
        Ok(aq) => (
            aq["current"]["pm10"].as_f64(),
            aq["current"]["pm2_5"].as_f64(),
            aq["current"]["us_aqi"].as_i64().map(|v| v as i32),
        ),
        Err(_) => (None, None, None),
    };

    // Next 24 hours starting from current hour prefix
    let cur_hour_prefix = fc.current.time.get(..13).unwrap_or("");
    let start_idx = fc
        .hourly
        .time
        .iter()
        .position(|t| t.as_str() >= cur_hour_prefix)
        .unwrap_or(0);
    let hourly: Vec<HourlyPoint> = (start_idx..(start_idx + 24).min(fc.hourly.time.len()))
        .map(|i| HourlyPoint {
            time: fc.hourly.time[i].clone(),
            temp_c: *fc.hourly.temperature_2m.get(i).unwrap_or(&0.0),
            weather_code: *fc.hourly.weather_code.get(i).unwrap_or(&0),
            precip_prob: fc.hourly.precipitation_probability.get(i).and_then(|v| *v).unwrap_or(0),
        })
        .collect();

    let daily: Vec<DailyPoint> = (0..fc.daily.time.len())
        .map(|i| DailyPoint {
            date: fc.daily.time[i].clone(),
            weather_code: *fc.daily.weather_code.get(i).unwrap_or(&0),
            temp_max: *fc.daily.temperature_2m_max.get(i).unwrap_or(&0.0),
            temp_min: *fc.daily.temperature_2m_min.get(i).unwrap_or(&0.0),
            precip_prob_max: fc.daily.precipitation_probability_max.get(i).and_then(|v| *v).unwrap_or(0),
        })
        .collect();

    let alerts = compute_alerts(
        fc.current.temperature_2m,
        fc.current.wind_speed_10m,
        fc.current.weather_code,
        pm10,
        pm2_5,
        is_korean,
    );

    let now_s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    Ok(WeatherSnapshot {
        location,
        temp_c: fc.current.temperature_2m,
        feels_like_c: fc.current.apparent_temperature,
        humidity: fc.current.relative_humidity_2m,
        wind_ms: fc.current.wind_speed_10m,
        weather_code: fc.current.weather_code,
        pm10,
        pm2_5,
        us_aqi,
        alerts,
        hourly,
        daily,
        fetched_epoch_s: now_s,
    })
}

fn compute_alerts(
    temp_c: f64,
    wind_ms: f64,
    code: i32,
    pm10: Option<f64>,
    pm2_5: Option<f64>,
    ko: bool,
) -> Vec<WeatherAlert> {
    let mut alerts = Vec::new();
    if temp_c >= 33.0 {
        alerts.push(WeatherAlert {
            level: if temp_c >= 35.0 { "danger" } else { "warning" }.into(),
            title: if ko { "폭염 주의" } else { "Heat Advisory" }.into(),
            detail: format!("{temp_c:.1}°C"),
        });
    } else if temp_c <= -12.0 {
        alerts.push(WeatherAlert {
            level: if temp_c <= -15.0 { "danger" } else { "warning" }.into(),
            title: if ko { "한파 주의" } else { "Cold Wave Advisory" }.into(),
            detail: format!("{temp_c:.1}°C"),
        });
    }
    if let Some(p10) = pm10 {
        if p10 >= 150.0 {
            alerts.push(WeatherAlert {
                level: "danger".into(),
                title: if ko { "황사 / 미세먼지 매우나쁨" } else { "Severe Dust (PM10)" }.into(),
                detail: format!("PM10 {p10:.0} µg/m³"),
            });
        }
    }
    if let Some(p25) = pm2_5 {
        if p25 >= 75.0 {
            alerts.push(WeatherAlert {
                level: "danger".into(),
                title: if ko { "초미세먼지 매우나쁨" } else { "Hazardous PM2.5" }.into(),
                detail: format!("PM2.5 {p25:.0} µg/m³"),
            });
        }
    }
    if wind_ms >= 14.0 {
        alerts.push(WeatherAlert {
            level: "warning".into(),
            title: if ko { "강풍 주의" } else { "High Wind" }.into(),
            detail: format!("{wind_ms:.1} m/s"),
        });
    }
    if matches!(code, 95 | 96 | 99) {
        alerts.push(WeatherAlert {
            level: "danger".into(),
            title: if ko { "뇌우 주의" } else { "Thunderstorm" }.into(),
            detail: if ko { "낙뢰 및 돌풍 주의" } else { "Lightning & gusts" }.into(),
        });
    }
    alerts
}

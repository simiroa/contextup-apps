export interface SavedLocation {
  name: string;
  lat: number;
  lon: number;
  manual: boolean;
}

export interface Settings {
  x: number | null;
  y: number | null;
  opacity: number;
  always_on_top: boolean;
  expanded: boolean;
  compact: boolean;
  active_tab: string;
  weather_location: SavedLocation | null;
  night_mode_enabled: boolean;
  night_mode_kelvin: number;
  migrated_from_registry: boolean;
}

export interface CpuCaches {
  l1_kb: number;
  l2_kb: number;
  l3_kb: number;
}

export interface CpuSnapshot {
  brand: string;
  usage_percent: number;
  per_core: number[];
  physical_cores: number;
  logical_cores: number;
  frequency_mhz: number;
  caches: CpuCaches;
  temp_c: number | null;
  power_w: number | null;
  sensor_source: string | null;
}

export interface RamSnapshot {
  used_gb: number;
  total_gb: number;
  usage_percent: number;
  speed_mhz: number | null;
}

export interface GpuSnapshot {
  available: boolean;
  backend: string;
  name: string;
  load_percent: number | null;
  temp_c: number | null;
  vram_used_mb: number | null;
  vram_total_mb: number | null;
  clock_mhz: number | null;
  power_w: number | null;
  power_limit_w: number | null;
  fan_percent: number | null;
}

export interface DiskSnapshot {
  mount: string;
  label: string;
  fs: string;
  used_gb: number;
  total_gb: number;
  usage_percent: number;
  read_mbs: number;
  write_mbs: number;
  active_percent: number;
}

export interface NetworkSnapshot {
  down_mbs: number;
  up_mbs: number;
  total_down_mb: number;
  total_up_mb: number;
  active_interface: string;
}

export interface HardwareSnapshot {
  cpu: CpuSnapshot;
  ram: RamSnapshot;
  gpu: GpuSnapshot;
  disks: DiskSnapshot[];
  network: NetworkSnapshot;
  open_ports_count: number;
  uptime_secs: number;
}

export interface InitPayload {
  settings: Settings;
  lang: string;
  manual: string;
  elevated: boolean;
  version: string;
  hardware: HardwareSnapshot | null;
}

export interface ProcessItem {
  pid: number;
  name: string;
  exe: string;
  cpu_percent: number;
  ram_mb: number;
  gpu_percent: number;
  vram_mb: number;
  net_kbs: number;
}

export interface ProcessListSnapshot {
  items: ProcessItem[];
  total_count: number;
  etw_active: boolean;
}

export interface MonitorInfo {
  device_name: string;
  friendly_name: string;
  is_primary: boolean;
  width: number;
  height: number;
  current_hz: number;
  available_hz: number[];
  brightness: number | null;
  ddc_supported: boolean;
  hdr_supported: boolean;
  hdr_enabled: boolean;
}

export interface GeoCandidate {
  name: string;
  admin1: string;
  country: string;
  lat: number;
  lon: number;
}

export interface HourlyPoint {
  time: string;
  temp_c: number;
  weather_code: number;
  precip_prob: number;
}

export interface DailyPoint {
  date: string;
  weather_code: number;
  temp_max: number;
  temp_min: number;
  precip_prob_max: number;
}

export interface WeatherAlert {
  level: 'warning' | 'danger';
  title: string;
  detail: string;
}

export interface WeatherSnapshot {
  location: SavedLocation;
  temp_c: number;
  feels_like_c: number;
  humidity: number;
  wind_ms: number;
  weather_code: number;
  pm10: number | null;
  pm2_5: number | null;
  us_aqi: number | null;
  alerts: WeatherAlert[];
  hourly: HourlyPoint[];
  daily: DailyPoint[];
  fetched_epoch_s: number;
}

export interface OpenPortItem {
  port: number;
  protocol: string;
  address: string;
  pid: number;
  process_name: string;
  exe: string;
}

export interface CleanupCategory {
  id: string;
  bytes: number;
  file_count: number;
  paths: string[];
}

export interface CleanupResult {
  freed_bytes: number;
  deleted_files: number;
  skipped_files: number;
}

export interface SpeedTestProgress {
  phase: 'idle' | 'ping' | 'download' | 'upload' | 'done' | 'cancelled' | 'error';
  progress: number;
  ping_ms: number | null;
  download_mbps: number | null;
  upload_mbps: number | null;
  error: string | null;
}

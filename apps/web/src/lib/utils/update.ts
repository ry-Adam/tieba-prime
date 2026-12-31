export type UpdateCheckStatus = 'up_to_date' | 'update_available' | 'no_release' | 'error';

export type UpdateAssetPlatform =
  | 'windows_setup'
  | 'windows_portable'
  | 'windows_zip'
  | 'linux_appimage'
  | 'linux_deb'
  | 'macos_dmg'
  | 'android_apk'
  | 'checksums'
  | 'other';

export interface UpdateAssetInfo {
  name: string;
  size: number;
  download_url: string;
  platform: UpdateAssetPlatform;
}

export interface UpdateCheckResult {
  status: UpdateCheckStatus;
  current_version: string;
  latest_version: string | null;
  has_update: boolean;
  release_name: string | null;
  release_url: string;
  published_at: string | null;
  release_notes: string | null;
  assets: UpdateAssetInfo[];
  recommended_asset: UpdateAssetInfo | null;
  checksums_url: string | null;
  checked_at: string;
  cached: boolean;
  source: string;
  error: string | null;
}

export interface UpdatePreferences {
  auto_check: boolean;
  skipped_version: string | null;
  mirror_prefix: string | null;
}

export type ClientPlatform = 'android' | 'windows' | 'macos' | 'linux' | 'web';

export const DEFAULT_RELEASES_URL = 'https://github.com/ry-Adam/tieba-prime/releases';

export function detectClientPlatform(input: {
  isMobileApp: boolean;
  isDesktop: boolean;
  userAgent?: string;
  platform?: string;
}): ClientPlatform {
  if (input.isMobileApp) return 'android';
  const combined = `${input.platform ?? ''} ${input.userAgent ?? ''}`.toLowerCase();
  if (input.isDesktop) {
    if (combined.includes('win')) return 'windows';
    if (combined.includes('mac') || combined.includes('darwin')) return 'macos';
    if (combined.includes('linux')) return 'linux';
  }
  return 'web';
}

export function isActiveUpdateAvailable(
  result: Pick<UpdateCheckResult, 'has_update' | 'latest_version'> | null | undefined,
  prefs: Pick<UpdatePreferences, 'skipped_version'> | null | undefined,
): boolean {
  if (!result?.has_update || !result.latest_version) return false;
  if (prefs?.skipped_version && result.latest_version === prefs.skipped_version) return false;
  return true;
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? Math.round(value) : value.toFixed(1)} ${units[unit]}`;
}

export function formatReleaseUrl(url: string | null | undefined): string {
  const trimmed = (url ?? '').trim();
  if (!trimmed) return DEFAULT_RELEASES_URL;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      return parsed.toString();
    }
  } catch {
    // 非法 URL，回退默认发布页
  }
  return DEFAULT_RELEASES_URL;
}

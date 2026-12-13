import { invoke } from '@tauri-apps/api/core';

/** A station stored on the server (Subsonic `getInternetRadioStations`). */
export interface ServerStation {
  id: string;
  name: string;
  stream_url: string;
}

/** A station stored on this device, so radio works without a server. */
export interface RadioFavorite {
  id: string;
  name: string;
  url: string;
}

/**
 * Radio IPC contract.
 *
 * One typed door per command keeps the mapping in a single place and lets the
 * server CRUD be tested without a window or a webview. Argument names are
 * camelCase because Tauri converts the Rust `snake_case` parameters — a
 * mismatch is a strict-invocation error, not a silent default.
 *
 * Two homes for a station, on purpose: the server (Navidrome) owns the ones the
 * user creates online, and `radio_favorites.json` owns the local ones so radio
 * keeps working with no server connected.
 */
export function listServerStations(): Promise<ServerStation[]> {
  return invoke('get_radio_stations');
}

export function createServerStation(name: string, streamUrl: string): Promise<void> {
  return invoke('create_radio_station', { name, streamUrl });
}

export function updateServerStation(id: string, name: string, streamUrl: string): Promise<void> {
  return invoke('update_radio_station', { id, name, streamUrl });
}

export function deleteServerStation(id: string): Promise<void> {
  return invoke('delete_radio_station', { id });
}

export function listFavorites(): Promise<RadioFavorite[]> {
  return invoke('list_radio_favorites');
}

export function addFavorite(name: string, url: string): Promise<RadioFavorite> {
  return invoke('add_radio_favorite', { name, url });
}

export function removeFavorite(id: string): Promise<void> {
  return invoke('remove_radio_favorite', { id });
}

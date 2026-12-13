import { invoke } from '@tauri-apps/api/core';

/** Config returned to the UI: password intentionally never crosses the bridge. */
export interface SavedConfig {
  server_url: string;
  user: string;
}

export interface Artist {
  id: string;
  name: string;
}

export interface MusicFolder {
  id: string;
  name?: string | null;
}

export interface Song {
  id: string;
  title: string;
  artist?: string | null;
  track?: number;
  disc_number?: number | null;
  replay_gain?: number | null;
  album_replay_gain?: number | null;
  duration?: number;
  album?: string | null;
  genre?: string | null;
  year?: number | null;
  /** Server cover id (resolved to a signed URL where it is painted). */
  cover_art?: string | null;
}

export interface Album {
  id: string;
  title: string;
  artist?: string | null;
  cover_art?: string | null;
  /** Server variants may omit the songs array (e.g. list contexts). */
  songs?: Song[];
}

export interface SearchResult3 {
  artist: Artist[];
  album: Album[];
  song: Song[];
}

/** Server playlists (Navidrome-style payloads; arrays are singular). */
export interface PlaylistSummary {
  id: string;
  name: string;
  song_count: number;
  duration: number;
}

export interface Playlist {
  id: string;
  name: string;
  entries?: Song[];
}

/**
 * Thin typed wrapper over the Tauri IPC commands for server setup.
 * Command contract lives in src-tauri (commands.rs).
 */
export class ServerApi {
  connect(url: string, user: string, password: string): Promise<void> {
    return invoke('connect_server', { url, user, password });
  }

  loadSavedConfig(): Promise<SavedConfig | null> {
    return invoke('load_server_config');
  }

  getArtists(musicFolderId?: string): Promise<Artist[]> {
    return invoke('get_artists', { musicFolderId: musicFolderId ?? null });
  }

  getMusicFolders(): Promise<MusicFolder[]> {
    return invoke('get_music_folders');
  }

  getArtist(id: string): Promise<Album[]> {
    return invoke('get_artist', { id });
  }

  getAlbum(id: string): Promise<Album> {
    return invoke('get_album', { id });
  }

  /** Album grid for the library view (alphabetical, 500 per page). */
  listAlbums(size = 500, offset = 0): Promise<Album[]> {
    return invoke('list_server_albums', { size, offset });
  }

  search(query: string, musicFolderId?: string): Promise<SearchResult3> {
    return invoke('search3', { query, musicFolderId: musicFolderId ?? null });
  }

  getPlaylists(): Promise<PlaylistSummary[]> {
    return invoke('get_playlists');
  }

  getPlaylist(id: string): Promise<Playlist> {
    return invoke('get_playlist', { id });
  }

  addTracksToPlaylist(id: string, songIds: string[]): Promise<void> {
    return invoke('add_tracks_to_playlist', { id, songIds });
  }

  removeTrackFromPlaylist(id: string, index: number): Promise<void> {
    return invoke('remove_track_from_playlist', { id, index });
  }

  starSong(id: string, starred: boolean): Promise<void> {
    return invoke('star_song', { id, starred });
  }

  scrobbleSong(id: string, submission: boolean): Promise<void> {
    return invoke('scrobble_song', { id, submission });
  }

  saveQueueAsPlaylist(name: string, songIds: string[]): Promise<void> {
    return invoke('save_queue_as_playlist', { name, songIds });
  }

  coverUrl(imageId: string): Promise<string> {
    return invoke('cover_art_url', { id: imageId });
  }
}

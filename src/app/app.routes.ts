import { Routes } from "@angular/router";

export const routes: Routes = [
  {
    path: "",
    loadComponent: () =>
      import("./views/connect/connect-view.component").then((m) => m.ConnectView),
  },
  {
    path: "library",
    loadComponent: () =>
      import("./views/library/library-view.component").then((m) => m.LibraryView),
  },
  {
    path: "local",
    loadComponent: () =>
      import("./views/local/local-view.component").then((m) => m.LocalView),
  },
  {
    path: "favorites",
    loadComponent: () =>
      import("./views/favorites/favorites-view.component").then((m) => m.FavoritesView),
  },
  {
    path: "podcasts",
    loadComponent: () =>
      import("./views/podcasts/podcasts-view.component").then((m) => m.PodcastsView),
  },
  {
    path: "radio",
    loadComponent: () =>
      import("./views/radio/radio-view.component").then((m) => m.RadioView),
  },
  {
    path: "view/:name",
    loadComponent: () =>
      import("./views/local/local-view.component").then((m) => m.LocalView),
  },
  {
    path: "inbox",
    loadComponent: () =>
      import("./views/inbox/inbox-view.component").then((m) => m.InboxView),
  },
  {
    path: "statistics",
    loadComponent: () =>
      import("./views/statistics/statistics-view.component").then((m) => m.StatisticsView),
  },
  {
    path: "dj",
    loadComponent: () =>
      import("./views/dj/dj-view.component").then((m) => m.DjView),
  },
  {
    path: "internet",
    loadComponent: () =>
      import("./views/internet/internet-view.component").then((m) => m.InternetView),
  },
  {
    path: "settings",
    loadComponent: () =>
      import("./views/settings/settings-view.component").then((m) => m.SettingsView),
  },
  {
    path: "playlists",
    loadComponent: () =>
      import("./views/playlists/playlists-view.component").then((m) => m.PlaylistsView),
  },
  {
    path: "artist/:id",
    loadComponent: () =>
      import("./views/artist/artist-view.component").then((m) => m.ArtistView),
  },
  {
    path: "album/:id",
    loadComponent: () =>
      import("./views/album/album-view.component").then((m) => m.AlbumView),
  },
];



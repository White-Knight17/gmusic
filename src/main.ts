import { bootstrapApplication } from "@angular/platform-browser";
import { AppComponent } from "./app/app.component";
import { appConfig } from "./app/app.config";
import { migrateStoragePrefix } from "./app/api/storage-migration";
import { hideSplash } from "./app/api/splash";
import { installContextMenuGuard } from "./app/ui/context-menu-guard";

// Must run before any service reads its preferences.
migrateStoragePrefix();
installContextMenuGuard();

bootstrapApplication(AppComponent, appConfig).catch((err) => {
  console.error(err);
  // The overlay is painted by index.html, so a boot that never happens would
  // leave it covering the window forever: take it away and let the error show.
  hideSplash();
});

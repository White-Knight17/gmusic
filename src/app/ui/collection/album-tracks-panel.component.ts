import { Component, inject, input, output } from '@angular/core';
import { I18n } from '../../i18n/i18n.service';
import { AlbumBlocks } from './album-blocks.component';
import { ArtistRail, type ArtistRailGesture, type RailArtist } from './artist-rail.component';
import { CoverGrid } from './cover-grid.component';
import { ArtSize, CollectionAlbum, CollectionTrack, albumCoverOf, type AlbumCoverResolver, type NameCoverResolver } from './models';

/**
 * MusicBee's "Album and Tracks" panel: artist rail on the left, album blocks on
 * the right, truncation note below.
 *
 * Both libraries render this same panel — the local one from its scanned
 * tracks, the server one from albums whose tracks arrive one request at a time.
 * Keeping it in one place is what stops the two panels from drifting apart.
 */
@Component({
  selector: 'app-album-tracks-panel',
  imports: [AlbumBlocks, ArtistRail, CoverGrid],
  template: `
    <div class="at-layout">
      <app-artist-rail
        [artists]="artists()"
        [selected]="selectedArtist()"
        [multiSelect]="multiSelectArtists()"
        [selectedArtists]="selectedArtists()"
        [selectedCount]="selectedArtists().size"
        [coverOf]="artistCoverOf()"
        (select)="selectArtist.emit($event)"
        (artistGesture)="artistGesture.emit($event)"
        (playSelected)="playSelectedArtists.emit()"
        (menu)="artistMenu.emit($event)" />
      <div class="at-body">
        <div class="at-display">
          <span class="view-toggle slanted two" role="group" aria-label="Display"
            [class.seg1]="display() === 'covers'">
            <button type="button" [class.on]="display() === 'blocks'" (click)="displayChange.emit('blocks')"
              [title]="i18n.t('at.blocks')" [attr.aria-pressed]="display() === 'blocks'"><span>{{ i18n.t('at.blocks') }}</span></button>
            <button type="button" [class.on]="display() === 'covers'" (click)="displayChange.emit('covers')"
              [title]="i18n.t('at.covers')" [attr.aria-pressed]="display() === 'covers'"><span>{{ i18n.t('at.covers') }}</span></button>
          </span>
        </div>
        @if (display() === 'covers') {
          <app-cover-grid
            [albums]="albums()"
            [coverOf]="coverOf()"
            [artSize]="artSize()"
            [showMeta]="true"
            [showPlay]="true"
            [showOpen]="true"
            [hiddenCount]="truncatedCount()"
            [emptyText]="emptyText()"
            [selectedKeys]="coverSelectedKeys()"
            [expandedAlbum]="expandedAlbum()"
            [showExpanderHeader]="showExpanderHeader()"
            [rowSelectedKeys]="selectedKeys()"
            [playingPath]="playingPath()"
            (pick)="pick.emit($event)"
            (open)="open.emit($event)"
            (play)="play.emit($event)"
            (contextMenu)="contextMenu.emit($event)"
            (rowSelect)="rowSelect.emit($event)"
            (playTrack)="playTrack.emit($event)"
            (rowMenu)="trackMenu.emit($event)"
            (addToPlaylist)="addToPlaylist.emit($event)"
            (collapse)="collapse.emit()" />
        } @else {
          <app-album-blocks
            [albums]="albums()"
            [coverOf]="coverOf()"
            [artSize]="artSize()"
            [emptyText]="emptyText()"
            [playingPath]="playingPath()"
            (play)="play.emit($event)"
            (shuffle)="shuffle.emit($event)"
            (addTo)="addTo.emit($event)"
            (enqueue)="enqueue.emit($event)"
            [selectedKeys]="selectedKeys()"
            (playTrack)="playTrack.emit($event)"
            (rowSelect)="rowSelect.emit($event)"
            (trackMenu)="trackMenu.emit($event)" />
          @if (truncatedCount() > 0) {
            <p class="muted at-more">{{ i18n.t('at.more', { count: truncatedCount() }) }}</p>
          }
        }
      </div>
    </div>
  `,
  styles: `
    :host {
      display: flex;
      flex: 1;
      min-height: 0;
      overflow: hidden;
    }

    .at-layout {
      display: flex;
      flex: 1;
      min-height: 0;
      overflow: hidden;
    }

    .at-body {
      display: flex;
      flex-direction: column;
      flex: 1;
      min-width: 0;
      min-height: 0;
    }

    .at-display {
      flex: none;
      padding: 0.35rem 0.6rem;
      display: flex;
      justify-content: flex-end;
    }

    .at-more {
      flex: none;
      margin: 0;
      padding: 0.3rem 0.9rem;
      border-top: 1px solid var(--border);
      font-size: var(--fs-small);
    }
  `,
})
export class AlbumTracksPanel {
  readonly i18n = inject(I18n);

  readonly albums = input.required<CollectionAlbum[]>();
  readonly artists = input<RailArtist[]>([]);
  /**
   * Artwork per album, forwarded to whichever display is on screen: the binding
   * subscribes to one album's signal, so a cover repaints one node.
   */
  readonly coverOf = input<AlbumCoverResolver>(albumCoverOf);
  /** Artwork per rail row, same contract for the artist column. */
  readonly artistCoverOf = input<NameCoverResolver | null>(null);
  readonly selectedArtist = input('');
  /** Local-only artist selection; false keeps Navidrome's single-select rail. */
  readonly multiSelectArtists = input(false);
  readonly selectedArtists = input<ReadonlySet<string>>(new Set<string>());
  readonly artistGesture = output<ArtistRailGesture>();
  readonly playSelectedArtists = output<void>();
  readonly artSize = input<ArtSize>('medium');
  readonly playingPath = input('');
  readonly emptyText = input('');
  /** Albums left out of the panel by the cap, for the note. */
  readonly truncatedCount = input(0);
  /** Artist right-click menu and the album-block extra actions. */
  readonly artistMenu = output<{ artist: string; x: number; y: number }>();
  readonly shuffle = output<CollectionAlbum>();
  readonly addTo = output<CollectionAlbum>();
  /** MusicBee's panel display toggle: album blocks or the covers grid. */
  readonly display = input<'blocks' | 'covers'>('blocks');
  readonly displayChange = output<'blocks' | 'covers'>();
  readonly pick = output<{ album: CollectionAlbum; additive: boolean }>();
  /** Album marking set for the covers grid (rows use `selectedKeys`). */
  readonly coverSelectedKeys = input<Set<string>>(new Set<string>());
  /** Right click over a cover, forwarded from the grid. */
  readonly contextMenu = output<{ album: CollectionAlbum; x: number; y: number }>();
  /** The info button: expand that album's tracks inline (host owns state). */
  readonly open = output<CollectionAlbum>();
  /** The album expanded inline below the covers grid (covers display only). */
  readonly expandedAlbum = input<CollectionAlbum | null>(null);
  /** The local library opts in; server album expansion remains unchanged. */
  readonly showExpanderHeader = input(false);
  readonly addToPlaylist = output<CollectionAlbum>();
  /** The expander's close affordance: the host owns the state. */
  readonly collapse = output<void>();
  readonly selectedKeys = input<Set<string>>(new Set<string>());
  readonly rowSelect = output<{
    album: CollectionAlbum;
    track: CollectionTrack;
    gesture: 'toggle' | 'range' | 'addRange' | 'select';
  }>();

  readonly selectArtist = output<string>();
  readonly play = output<CollectionAlbum>();
  readonly enqueue = output<CollectionAlbum>();
  readonly playTrack = output<{ album: CollectionAlbum; track: CollectionTrack }>();
  readonly trackMenu = output<{ track: CollectionTrack; x: number; y: number }>();
}

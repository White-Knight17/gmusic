import { DoubleClick } from '../list-nav';
import type { CollectionAlbum, CollectionTrack } from './models';

export type RowGesture = 'toggle' | 'range' | 'addRange' | 'select';

/**
 * The row click contract every track list shares, in one place: Ctrl
 * toggles, Ctrl+Shift adds the range, Shift ranges, double click plays,
 * plain click enters the selection.
 */
export function trackRowClick(
  double: DoubleClick,
  album: CollectionAlbum,
  track: CollectionTrack,
  event: MouseEvent | undefined,
  emit: (gesture: RowGesture) => void,
  play: () => void,
): void {
  if (event && (event.ctrlKey || event.metaKey)) {
    event.preventDefault();
    emit(event.shiftKey ? 'addRange' : 'toggle');
    return;
  }
  if (event && event.shiftKey) {
    event.preventDefault();
    emit('range');
    return;
  }
  if (double.isDouble(track.path)) {
    play();
    return;
  }
  emit('select');
}

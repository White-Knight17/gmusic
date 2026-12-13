import { describe, expect, it } from 'vitest';
import { averageRating, filterNarrows, type CollectionTrack } from './models';
import { parseFilter, type FilterFields } from '../../api/filter';

/** A track only matters here by its path: ratings are keyed by file path. */
const track = (path: string): CollectionTrack => ({ path, title: path, duration: 180 });

describe('averageRating', () => {
  it('averages the rated tracks of an album with one decimal', () => {
    const tracks = [track('/a'), track('/b'), track('/c')];
    const ratings = { '/a': 4, '/b': 4, '/c': 5 };

    expect(averageRating(tracks, ratings)).toBe('4.3');
  });

  it('returns null when no track of the album is rated', () => {
    expect(averageRating([track('/a'), track('/b')], {})).toBeNull();
    expect(averageRating([], { '/a': 5 })).toBeNull();
    expect(averageRating(undefined, { '/a': 5 })).toBeNull();
  });

  it('ignores unrated files instead of counting them as zero', () => {
    const tracks = [track('/a'), track('/b'), track('/c'), track('/d')];
    const ratings = { '/a': 5, '/b': 2 };

    // 5 + 2 over two rated tracks. Counting the unrated ones as 0 would say 1.8.
    expect(averageRating(tracks, ratings)).toBe('3.5');
  });

  it('treats a cleared star (stored as 0 in memory) as unrated', () => {
    // LocalLibrary keeps the cleared entry as 0 until the next reload.
    expect(averageRating([track('/a'), track('/b')], { '/a': 4, '/b': 0 })).toBe('4.0');
  });

  it('shows the value of a single rated track', () => {
    expect(averageRating([track('/a')], { '/a': 3 })).toBe('3.0');
  });
});

describe('filterNarrows', () => {
  /**
   * The relation exists so a view can filter its previous result instead of the
   * whole library. A wrong `true` would silently drop rows, so the cases below
   * are checked against the parser itself, not against a second opinion.
   */
  const rows: FilterFields[] = [
    { title: 'Rock the Boat', artist: 'Ado', album: 'Alpha', genre: 'Rock', year: 1999, extra: '/m/1.flac' },
    { title: 'Rocket Man', artist: 'Other', album: 'Beta', genre: 'Rocky', year: 1990, extra: '/m/2.flac' },
    { title: 'Title Track', artist: 'Ado', album: 'Gamma', genre: 'Jazz', year: 2005, extra: '/m/3.flac', rating: 5 },
    { title: 'Nothing', artist: 'Nova', album: 'Delta', genre: 'Pop', year: 2010, extra: '/m/4.flac', rating: 4 },
  ];
  const texts = [
    '',
    'rock',
    'ro',
    'roc',
    'genre:rock',
    'genre:ro',
    'genre:roc',
    'genre:rocky',
    'rating:>=4',
    'rating:>=45',
    'rating:4',
    'rating:45',
    'title',
    'title:x',
    'year:199',
    'year:1999',
    '1999',
    '199',
    'rock 1999',
    '1999 rock',
    'genre:rock 1999',
  ];

  it('only claims narrowings the parser agrees with, over every pair of texts', () => {
    for (const wider of texts) {
      for (const narrower of texts) {
        if (!filterNarrows(wider, narrower)) {
          continue;
        }
        const wide = parseFilter(wider);
        const narrow = parseFilter(narrower);
        for (const row of rows) {
          if (narrow.matches(row)) {
            expect(wide.matches(row), `${narrower} is not narrower than ${wider}`).toBe(true);
          }
        }
      }
    }
  });

  it('accepts an appended term and refuses a removed one', () => {
    expect(filterNarrows('genre:rock', 'genre:rock 1999')).toBe(true);
    expect(filterNarrows('genre:rock 1999', 'genre:rock')).toBe(false);
    expect(filterNarrows('', 'rock')).toBe(true);
  });

  it('accepts a needle that grew, in free text and in a field value', () => {
    expect(filterNarrows('ro', 'rock')).toBe(true);
    // The haystack match is a substring one, so the longer needle can only match less.
    // (free text and field values are both `includes`)
    expect(filterNarrows('rock', 'ro')).toBe(false);
    expect(filterNarrows('genre:ro', 'genre:roc')).toBe(true);
    // Case and spacing are the parser's, not the caller's.
    expect(filterNarrows('ROCK   1999', 'rock 1999')).toBe(true);
  });

  it('refuses a token that grew into a field name', () => {
    // `title` is free text (matched against the haystack); `title:x` is a field
    // filter (matched against the title alone): the first is not implied.
    expect(filterNarrows('title', 'title:x')).toBe(false);
    expect(filterNarrows('title:', 'title:x')).toBe(false);
  });

  it('treats rating: as a parsed expression, never as a needle', () => {
    // `>=45` is not a narrowing of `>=4` by substring, and `45` is not four stars.
    expect(filterNarrows('rating:>=4', 'rating:>=45')).toBe(false);
    expect(filterNarrows('rating:4', 'rating:45')).toBe(false);
    expect(filterNarrows('rating:>=4', 'rating:>=4')).toBe(true);
  });
});

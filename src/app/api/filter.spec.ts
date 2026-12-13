import { describe, expect, it } from 'vitest';
import { parseFilter, splitFilter } from './filter';

const row = {
  title: 'Ready Steady Go',
  artist: "L'Arc-en-Ciel",
  album: 'Fullmetal Alchemist',
  genre: 'Anime',
  year: 2012,
  extra: '/music/anime/03 ready steady go.flac',
};

describe('parseFilter', () => {
  it('is inactive for empty text', () => {
    const filter = parseFilter('   ');
    expect(filter.active).toBe(false);
    expect(filter.matches(row)).toBe(true);
  });

  it('matches free text against title, artist, album and the extra haystack', () => {
    expect(parseFilter('steady').matches(row)).toBe(true);
    expect(parseFilter('larc').matches(row)).toBe(false);
    expect(parseFilter("l'arc").matches(row)).toBe(true);
    expect(parseFilter('fullmetal').matches(row)).toBe(true);
    expect(parseFilter('music/anime').matches(row)).toBe(true);
    expect(parseFilter('nothing').matches(row)).toBe(false);
  });

  it('filters a single field with a prefix', () => {
    expect(parseFilter('artist:l\'arc').matches(row)).toBe(true);
    expect(parseFilter('artist:miwa').matches(row)).toBe(false);
    expect(parseFilter('genre:anime').matches(row)).toBe(true);
    expect(parseFilter('year:2012').matches(row)).toBe(true);
    expect(parseFilter('year:1999').matches(row)).toBe(false);
    expect(parseFilter('album:fullmetal').matches(row)).toBe(true);
    expect(parseFilter('title:ready').matches(row)).toBe(true);
  });

  it('combines prefixes and free text', () => {
    expect(parseFilter('artist:l\'arc steady').matches(row)).toBe(true);
    expect(parseFilter('artist:l\'arc nomatch').matches(row)).toBe(false);
    expect(parseFilter('genre:anime year:2012').matches(row)).toBe(true);
  });

  it('treats an unknown prefix as free text', () => {
    const filter = parseFilter('path:music');
    expect(filter.active).toBe(true);
    expect(filter.matches(row)).toBe(false);
  });

  it('is case-insensitive', () => {
    expect(parseFilter('ARTIST:L\'ARC').matches(row)).toBe(true);
  });
});

describe('splitFilter', () => {
  it('separates field tokens from free text', () => {
    expect(splitFilter('album:Fullmetal aos')).toEqual({
      text: 'aos',
      album: 'fullmetal',
    });
  });

  it('keeps every field the SQL query understands', () => {
    expect(splitFilter('title:a artist:b genre:rock year:2012')).toEqual({
      text: '',
      title: 'a',
      artist: 'b',
      genre: 'rock',
      year: '2012',
    });
  });

  it('matches the parser it mirrors', () => {
    const parts = splitFilter('ado');
    expect(parts.text).toBe('ado');
    // Same answer as the in-memory filter for a row that matches.
    expect(
      parseFilter('ado').matches({ title: 'Usseewa', artist: 'Ado', album: 'Best' }),
    ).toBe(true);
  });

  it('is empty for an empty filter', () => {
    expect(splitFilter('   ')).toEqual({ text: '' });
  });
});

describe('rating filters', () => {
  // Unrated is 0 stars on both sides (SQL coalesces the join, the UI defaults).
  const rated = (rating: number | null) => ({ ...row, rating });

  it('accepts rating:N as exactly N stars', () => {
    expect(parseFilter('rating:4').matches(rated(4))).toBe(true);
    expect(parseFilter('rating:4').matches(rated(3))).toBe(false);
    // The explicit operator is the same rule (`library_db::rating_filter`).
    expect(parseFilter('rating:=4').matches(rated(4))).toBe(true);
    expect(parseFilter('rating:=4').matches(rated(5))).toBe(false);
  });

  it('accepts rating:>=N', () => {
    expect(parseFilter('rating:>=4').matches(rated(5))).toBe(true);
    expect(parseFilter('rating:>=4').matches(rated(4))).toBe(true);
    expect(parseFilter('rating:>=4').matches(rated(3))).toBe(false);
  });

  it('accepts rating:>N', () => {
    expect(parseFilter('rating:>4').matches(rated(5))).toBe(true);
    expect(parseFilter('rating:>4').matches(rated(4))).toBe(false);
  });

  it('accepts rating:<=N', () => {
    expect(parseFilter('rating:<=2').matches(rated(2))).toBe(true);
    expect(parseFilter('rating:<=2').matches(rated(3))).toBe(false);
  });

  it('accepts rating:<N', () => {
    expect(parseFilter('rating:<2').matches(rated(1))).toBe(true);
    expect(parseFilter('rating:<2').matches(rated(2))).toBe(false);
  });

  it('counts an unrated track as 0 stars', () => {
    expect(parseFilter('rating:>=1').matches(rated(null))).toBe(false);
    expect(parseFilter('rating:4').matches(rated(null))).toBe(false);
    expect(parseFilter('rating:0').matches(rated(null))).toBe(true);
  });

  it('matches nothing when the value is not a number', () => {
    expect(parseFilter('rating:abc').matches(rated(4))).toBe(false);
  });

  it('hands the comparison to the SQL query unchanged', () => {
    expect(splitFilter('rating:>=4 ao')).toEqual({ text: 'ao', rating: '>=4' });
    expect(splitFilter('rating:4')).toEqual({ text: '', rating: '4' });
  });

  it('ands every rating term, in memory and in the query', () => {
    // Two terms reach the same text: the user typed one and the browser pane
    // adds another (`rating:>=3` + `rating:<5`). Holding only the last one in
    // `splitFilter` made SQL and the in-memory matcher disagree.
    const both = parseFilter('rating:>=3 rating:<5');
    expect(both.matches(rated(3))).toBe(true);
    expect(both.matches(rated(4))).toBe(true);
    expect(both.matches(rated(5))).toBe(false);
    expect(both.matches(rated(2))).toBe(false);

    expect(splitFilter('rating:>=3 rating:<5')).toEqual({ text: '', rating: '>=3 <5' });
    expect(splitFilter('rating:>=3 rating:<5 ao')).toEqual({ text: 'ao', rating: '>=3 <5' });
  });

  it('combines a rating with the other fields', () => {
    expect(parseFilter('genre:anime rating:>=4').matches(rated(5))).toBe(true);
    expect(parseFilter('genre:anime rating:>=4').matches(rated(3))).toBe(false);
    expect(parseFilter('genre:rock rating:>=4').matches(rated(5))).toBe(false);
  });
});

/** PRESERVE: the forms the filter accepted before `rating:` existed. */
describe('the prefixes the filter already supported', () => {
  it('keeps matching every field and free text', () => {
    expect(parseFilter('title:ready').matches(row)).toBe(true);
    expect(parseFilter('artist:l\'arc').matches(row)).toBe(true);
    expect(parseFilter('album:fullmetal').matches(row)).toBe(true);
    expect(parseFilter('genre:anime').matches(row)).toBe(true);
    expect(parseFilter('year:2012').matches(row)).toBe(true);
    expect(parseFilter('steady').matches(row)).toBe(true);
    expect(parseFilter('year:1999').matches(row)).toBe(false);
  });

  it('still splits every prefix for the SQL query', () => {
    expect(
      splitFilter('title:ready artist:l\'arc album:fullmetal genre:anime year:2012 steady'),
    ).toEqual({
      text: 'steady',
      title: 'ready',
      artist: "l'arc",
      album: 'fullmetal',
      genre: 'anime',
      year: '2012',
    });
  });
});

describe('free-text tokens', () => {
  it('matches tokens in any order, like the SQL side', () => {
    // The paged list runs one LIKE per token; requiring the contiguous phrase
    // here made the view and the query disagree on the same filter.
    const parsed = parseFilter('best ado');
    expect(parsed.matches({ title: 'Usseewa', artist: 'Ado', album: 'Best' })).toBe(true);
  });

  it('still requires every token', () => {
    const parsed = parseFilter('ado zzz');
    expect(parsed.matches({ title: 'Usseewa', artist: 'Ado', album: 'Best' })).toBe(false);
  });
});

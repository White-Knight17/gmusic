import { describe, expect, it } from 'vitest';
import {
  expandGenre,
  formatGroups,
  groupingLabel,
  matchesHierarchy,
  parentOf,
  parseGroups,
} from './tag-hierarchy';

const groups = { Rock: ['Punk', 'Hardcore'], Electronic: ['House', 'Techno'] };

describe('tag hierarchy', () => {
  it('finds the parent of a genre, ignoring case and spaces', () => {
    expect(parentOf(groups, 'punk')).toBe('Rock');
    expect(parentOf(groups, ' HARDCORE ')).toBe('Rock');
    expect(parentOf(groups, 'House')).toBe('Electronic');
    expect(parentOf(groups, 'Jazz')).toBeNull();
    expect(parentOf(groups, '')).toBeNull();
  });

  it('groups by the parent and falls back to the raw genre', () => {
    expect(groupingLabel(groups, 'Techno')).toBe('Electronic');
    expect(groupingLabel(groups, 'Jazz')).toBe('Jazz');
    expect(groupingLabel(groups, '  ')).toBe('');
  });

  it('matches a parent filter against its children', () => {
    expect(matchesHierarchy(groups, 'Punk', 'Rock')).toBe(true);
    expect(matchesHierarchy(groups, 'Rock', 'rock')).toBe(true);
    expect(matchesHierarchy(groups, 'Punk', 'Punk')).toBe(true);
    expect(matchesHierarchy(groups, 'Punk', 'Hardcore')).toBe(false);
    expect(matchesHierarchy(groups, 'Jazz', 'Rock')).toBe(false);
    expect(matchesHierarchy(groups, null, '')).toBe(true);
  });

  it('parses and formats the editor syntax', () => {
    const text = 'Rock: Punk, Hardcore\nElectronic: House , Techno\nbroken line';
    const parsed = parseGroups(text);
    expect(parsed).toEqual(groups);
    expect(parseGroups(formatGroups(parsed))).toEqual(parsed);
  });
});

describe('expandGenre', () => {
  const groups = { Rock: ['Punk', 'Hardcore'], Electronic: ['House'] };

  it('returns the parent and its children', () => {
    expect(expandGenre(groups, 'Rock')).toEqual(['Rock', 'Punk', 'Hardcore']);
  });

  it('keeps a child as itself', () => {
    expect(expandGenre(groups, 'Punk')).toEqual(['Punk']);
  });

  it('returns nothing for no filter', () => {
    expect(expandGenre(groups, '')).toEqual([]);
  });
});

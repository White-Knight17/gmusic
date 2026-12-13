import { matchPreset } from './eq-auto';

describe('genre to equalizer preset', () => {
  it('matches the specific genres of this library first', () => {
    expect(matchPreset('Anime')).toBe('jpop');
    expect(matchPreset('J-Pop')).toBe('jpop');
    expect(matchPreset('Vocaloid, J-Rock')).toBe('jpop');
  });

  it('maps the common families', () => {
    expect(matchPreset('Rock')).toBe('rock');
    expect(matchPreset('Hardcore, Punk')).toBe('rock');
    expect(matchPreset('Electronic')).toBe('electronic');
    expect(matchPreset('Synth-pop')).toBe('electronic');
    expect(matchPreset('Soundtrack')).toBe('classical');
    expect(matchPreset('Orchestral; Game Score')).toBe('classical');
    expect(matchPreset('Hip-Hop')).toBe('hiphop');
    expect(matchPreset('Jazz')).toBe('jazz');
    expect(matchPreset('Acoustic')).toBe('acoustic');
  });

  it('leaves unknown or empty genres alone', () => {
    expect(matchPreset('Salsa criolla')).toBeNull();
    expect(matchPreset('')).toBeNull();
    expect(matchPreset(null)).toBeNull();
    expect(matchPreset(undefined)).toBeNull();
  });
});

import { beforeEach, describe, expect, it } from 'vitest';
import { PlaybackSettings } from './playback-settings';

describe('PlaybackSettings', () => {
  beforeEach(() => localStorage.clear());

  it('reads the defaults when nothing was stored', () => {
    const settings = new PlaybackSettings();
    expect(settings.volume()).toBe(0.8);
    expect(settings.repeat()).toBe('off');
    expect(settings.crossfadeSecs()).toBe(0);
    expect(settings.autoDjInitial()).toBe(15);
    expect(settings.shutdownMode()).toBe('off');
  });

  it('clamps every numeric value and persists it', () => {
    const settings = new PlaybackSettings();
    settings.setVolume(4);
    settings.setCrossfade(99);
    settings.setAutoDjMix(-500);
    settings.setSkipShortSecs(-10);
    settings.setShutdownMinutes(9_999);

    expect(settings.volume()).toBe(1);
    expect(settings.crossfadeSecs()).toBe(12);
    expect(settings.autoDjMix()).toBe(-100);
    expect(settings.skipShortSecs()).toBe(0);
    expect(settings.shutdownMinutes()).toBe(600);

    const stored = JSON.parse(
      JSON.stringify({
        volume: localStorage.getItem('gm.volume'),
        crossfade: localStorage.getItem('gm.crossfade'),
        mix: localStorage.getItem('gm.autoDjMix'),
      }),
    );
    expect(stored).toEqual({ volume: '1', crossfade: '12', mix: '-100' });
  });

  it('round-trips through a new instance', () => {
    new PlaybackSettings().setAutoDjSelection('higher-rated');
    new PlaybackSettings().setShuffle(true);
    const settings = new PlaybackSettings();
    expect(settings.autoDjSelection()).toBe('higher-rated');
    expect(settings.shuffle()).toBe(true);
  });

  it('offers the wave bar or the plain bar and remembers the choice', () => {
    // S1: the transport's envelope is a preference, not a law.
    expect(new PlaybackSettings().waveBar()).toBe(true);
    const settings = new PlaybackSettings();
    settings.setWaveBar(false);
    expect(localStorage.getItem('gm.waveBar')).toBe('0');
    expect(settings.waveBar()).toBe(false);
    expect(new PlaybackSettings().waveBar()).toBe(false);
  });

  it('keeps the top-rated threshold at 4 by default and remembers a change', () => {
    // S2: the library's "Mejor valorados" pane reads its N from this preference.
    expect(new PlaybackSettings().topRatedStars()).toBe(4);

    const settings = new PlaybackSettings();
    settings.setTopRatedStars(5);
    expect(localStorage.getItem('gm.topRatedStars')).toBe('5');
    expect(settings.topRatedStars()).toBe(5);
    expect(new PlaybackSettings().topRatedStars()).toBe(5);

    // 1..5 is the whole range a row of stars can mean.
    settings.setTopRatedStars(9);
    expect(settings.topRatedStars()).toBe(5);
    settings.setTopRatedStars(0);
    expect(settings.topRatedStars()).toBe(1);
  });

  it('ignores a corrupted stored value', () => {
    localStorage.setItem('gm.volume', 'not-a-number');
    localStorage.setItem('gm.rgMode', 'nonsense');
    const settings = new PlaybackSettings();
    expect(settings.volume()).toBe(0.8);
    expect(settings.rgMode()).toBe('nonsense');
  });
});

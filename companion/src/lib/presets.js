// Built-in EQ presets. Each returns a full settings object (preamp + 10 bands).
const CENTRES = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

const peaks = (gains, preamp = 0) => ({
  preamp_db: preamp,
  bands: CENTRES.map((f, i) => ({ kind: "Peak", enabled: true, freq_hz: f, gain_db: gains[i], q: 1.41 })),
});

export const PRESETS = {
  Flat: () => peaks([0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
  "Bass boost": () => {
    const s = peaks([0, 0, 0, 0, 0, 0, 0, 0, 0, 0], -6);
    s.bands[0] = { kind: "LowShelf", enabled: true, freq_hz: 105, gain_db: 6, q: 0.71 };
    return s;
  },
  "V-shape": () => peaks([5, 4, 2, 0, -2, -2, 0, 2, 4, 5], -5),
  Vocal: () => peaks([-2, -2, -1, 0, 2, 3, 3, 2, 0, -1], -3),
  "Treble soften": () => {
    const s = peaks([0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    s.bands[9] = { kind: "HighShelf", enabled: true, freq_hz: 6000, gain_db: -4, q: 0.71 };
    s.bands[8] = { kind: "Peak", enabled: true, freq_hz: 6500, gain_db: -2, q: 3 };
    return s;
  },
};

export const BUILTIN_SCALES = [
  {
    id: "12-tet",
    name: "12-TET (Equal Temperament)",
    isTwelveTet: true,
    scl: `! 12-TET equal temperament
12-TET
12
!
100.0
200.0
300.0
400.0
500.0
600.0
700.0
800.0
900.0
1000.0
1100.0
2/1
`,
  },
  {
    id: "5-limit-ji",
    name: "5-Limit Just Intonation (12-tone)",
    isTwelveTet: false,
    scl: `! 5-limit symmetric just intonation
5-Limit Just Intonation
12
!
16/15
9/8
6/5
5/4
4/3
45/32
3/2
8/5
5/3
9/5
15/8
2/1
`,
  },
  {
    id: "pythagorean",
    name: "Pythagorean (12-tone)",
    isTwelveTet: false,
    scl: `! Pythagorean 12-tone scale
Pythagorean
12
!
256/243
9/8
32/27
81/64
4/3
729/512
3/2
128/81
27/16
16/9
243/128
2/1
`,
  },
  {
    id: "meantone-quarter",
    name: "1/4-Comma Meantone",
    isTwelveTet: false,
    scl: `! Quarter-comma meantone
1/4-Comma Meantone
12
!
76.0490
193.1569
310.2647
386.3137
503.4216
579.4706
696.5784
772.6274
889.7353
1006.8431
1082.8922
2/1
`,
  },
  {
    id: "19-tet",
    name: "19-TET",
    isTwelveTet: false,
    scl: `! 19-tone equal temperament
19-TET
19
!
63.1579
126.3158
189.4737
252.6316
315.7895
378.9474
442.1053
505.2632
568.4211
631.5789
694.7368
757.8947
821.0526
884.2105
947.3684
1010.5263
1073.6842
1136.8421
2/1
`,
  },
];

const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/**
 * Formats a target frequency as an equal-tempered note name (when close to
 * 12-TET around A4=440 Hz) or a scale degree label for arbitrary microtonal scales.
 */
export function formatTargetLabel(targetHz, degree, isTwelveTet, rootHz) {
  if (isTwelveTet && Number.isFinite(targetHz) && targetHz > 0 && Math.abs(rootHz - 440.0) < 1e-6) {
    const midi = Math.round(69 + 12 * Math.log2(targetHz / 440.0));
    const name = NOTE_NAMES[((midi % 12) + 12) % 12];
    const octave = Math.floor(midi / 12) - 1;
    return `${name}${octave}`;
  }
  return `Deg ${degree}`;
}

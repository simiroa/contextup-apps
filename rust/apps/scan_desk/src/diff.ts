// Which words of the second reading are not in the first, in order (longest common run of words).
export type Piece = { text: string; differs: boolean };

const MAX_WORDS = 3000;

export function marked(first: string, second: string): Piece[] {
  const words = (s: string) => s.split(/\s+/).filter(Boolean).slice(0, MAX_WORDS);
  const a = words(first);
  // The spaces stay in the pieces, so the second reading keeps its layout.
  const tokens = second.split(/(\s+)/);
  const b = tokens.filter((x) => x.trim()).slice(0, MAX_WORDS);
  const table = Array.from({ length: a.length + 1 }, () => new Uint16Array(b.length + 1));
  for (let i = a.length - 1; i >= 0; i--) {
    for (let j = b.length - 1; j >= 0; j--) {
      table[i][j] = a[i] === b[j] ? table[i + 1][j + 1] + 1 : Math.max(table[i + 1][j], table[i][j + 1]);
    }
  }
  const common = new Set<number>();
  for (let i = 0, j = 0; i < a.length && j < b.length; ) {
    if (a[i] === b[j]) {
      common.add(j);
      i++;
      j++;
    } else if (table[i + 1][j] >= table[i][j + 1]) i++;
    else j++;
  }
  let word = 0;
  return tokens.map((text) => {
    if (!text.trim()) return { text, differs: false };
    return { text, differs: !common.has(word++) };
  });
}

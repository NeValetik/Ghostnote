/** What search looks at. */
export interface Searchable {
  title: string;
  group: string;
  keywords: string;
}

/** How well one word fits: the title counts most, and the start of a word more than its middle. */
function wordScore(word: string, item: Searchable): number {
  const at = (text: string, start: number, inside: number) => {
    const t = text.toLowerCase();
    if (t.startsWith(word)) return start + 1;
    if (t.split(/[\s/(.:-]+/).some((part) => part.startsWith(word))) return start;
    return word.length > 2 && t.includes(word) ? inside : 0;
  };
  return Math.max(at(item.title, 10, 6), at(item.keywords, 5, 3), at(item.group, 3, 1));
}

/** Items that match every word of the query, best first. An empty query keeps the order. */
export function searchItems<T extends Searchable>(items: T[], query: string): T[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return items;
  return items
    .map((item) => {
      const scores = words.map((w) => wordScore(w, item));
      return { item, score: scores.includes(0) ? 0 : scores.reduce((a, b) => a + b, 0) };
    })
    .filter((r) => r.score > 0)
    .sort((a, b) => b.score - a.score || a.item.title.length - b.item.title.length)
    .map((r) => r.item);
}

export function sortUpstreams<T extends { name: string }>(providers: readonly T[], names: readonly string[]): T[] {
  const ranks = new Map(names.map((name, index) => [name, index]));
  return [...providers].sort((a, b) =>
    (ranks.get(a.name) ?? names.length) - (ranks.get(b.name) ?? names.length),
  );
}

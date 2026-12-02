export function sortUpstreams<T extends { name: string }>(providers: readonly T[], names: readonly string[]): T[] {
  const ranks = new Map(names.map((name, index) => [name, index]));
  return [...providers].sort((a, b) =>
    (ranks.get(a.name) ?? names.length) - (ranks.get(b.name) ?? names.length),
  );
}

export function readUpstreamOrder(key: string): string[] {
  try {
    const value: unknown = JSON.parse(window.localStorage.getItem(key) ?? "null");
    return Array.isArray(value) ? value.filter((name): name is string => typeof name === "string") : [];
  } catch {
    return [];
  }
}

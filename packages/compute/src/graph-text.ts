/**
 * Preserve the numeric type of a host double such as 1e20 on the way to the
 * graph parser. JSON.stringify emits bare digits for these, indistinguishable
 * from an exact integer literal. Leave strings and safe numbers alone.
 */
export function stringifyGraph(graph: unknown): string {
  const json = JSON.stringify(graph);
  if (!/\d{16}/.test(json)) return json;
  return json.replace(/"(?:[^"\\]|\\.)*"|-?\d+(?:\.\d+)?(?:e[+-]?\d+)?/g, (token) =>
    token[0] !== '"' && Math.abs(Number(token)) >= 2 ** 53 && !token.includes('e')
      ? `${token}.0`
      : token,
  );
}

/**
 * The one conversion between the native UTF-8 byte offsets and the UTF-16
 * indices of JavaScript strings. `units[byte]` is a string index and
 * `bytes[index] - 1` a byte offset.
 */
export function positions(text: string) {
  const bytes = new Uint32Array(text.length + 1);
  const units = new Uint32Array(text.length * 3 + 1);
  let offset = 0;
  let index = 0;
  for (const character of text) {
    units[offset] = index;
    bytes[index] = offset + 1; // zero marks the middle of a surrogate pair
    const value = character.codePointAt(0)!;
    offset += value < 0x80 ? 1 : value < 0x800 ? 2 : value < 0x10000 ? 3 : 4;
    index += character.length;
  }
  units[offset] = index;
  bytes[index] = offset + 1;
  return { bytes, units };
}

/** The UTF-8 offset of a string index; inside a surrogate pair, that of its start. */
export function byteAt({ bytes }: { bytes: Uint32Array }, unit: number) {
  return (bytes[unit] || bytes[unit - 1]!) - 1;
}

// Made-up rider names for the kill feed, picked from the rider id so every
// client shows the same name for the same rider. Players and bots alike get
// one (until accounts bring real names).

const FIRST = [
  "Dusty", "Swift", "Amber", "Copper", "Misty", "Rusty", "Silver", "Thistle",
  "Breezy", "Cinder", "Maple", "Pepper", "Saffron", "Juniper", "Clover", "Ember",
  "Hazel", "Indigo", "Marigold", "Nutmeg", "Pebble", "Quill", "Sable", "Tansy",
  "Willow", "Bramble", "Cobalt", "Fennel", "Garnet", "Linden", "Moss", "Rowan",
];
const LAST = [
  "Hoof", "Mane", "Gale", "Ridge", "Spur", "Saddle", "Dune", "Fern",
  "Harrow", "Kestrel", "Lark", "Meadow", "Bluff", "Canyon", "Thorn", "Wren",
  "Brook", "Cliff", "Drifter", "Falcon", "Hollow", "Marsh", "Pike", "Rambler",
  "Steppe", "Trail", "Vale", "Whistle", "Badger", "Comet", "Heron", "Otter",
];

/// The name for rider `id`, e.g. "Copper Kestrel".
export function nameFor(id) {
  let h = Math.imul(id | 0, 0x9e3779b1) >>> 0;
  h ^= h >>> 15;
  h = Math.imul(h, 0x85ebca77) >>> 0;
  h = (h ^ (h >>> 13)) >>> 0;
  return `${FIRST[h % FIRST.length]} ${LAST[(h >>> 8) % LAST.length]}`;
}

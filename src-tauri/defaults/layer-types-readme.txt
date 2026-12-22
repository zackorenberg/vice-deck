Layer types
===========

Each .json file in this folder tells Vice Deck about one type of layer.
After adding or changing a file, press "Reload" on the Layers page.

- A new "id" adds a type. Its layers are then found and started like any other.
- The "id" of a type Vice Deck already has (darner, larp, larp-more-better, mandy, minixs,
  tequila, victory, victory-suspect, vodka) changes only what the file lists. Everything else stays as it is.
- A file with a mistake is left out. The Layers page says what is wrong with it.
- To stop using a file, move it out of this folder and press Reload.

A file decides how a layer is started. Only add files from people you trust.

The smallest file for a layer that works like larp:

{
  "format": 1,
  "id": "my-layer",
  "label": "My layer",
  "extends": "larp-family",
  "detect": {
    "exeNames": ["mylayer.exe"],
    "prefixInExe": "MYLAYER",
    "folderNames": ["mylayer"]
  },
  "prefixes": ["MYLAYER"],
  "processNames": ["mylayer"]
}

"prefixes" is how the names of the layer's variables start: MYLAYER for MYLAYER_GAME_DIR.
All the other fields are described in docs\LAYER-TYPES.md.

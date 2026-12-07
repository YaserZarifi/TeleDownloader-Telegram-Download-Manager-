import test from "node:test";
import assert from "node:assert/strict";
import { groupBrowserMedia } from "../src/lib/media-groups.ts";

function media(message_id, name, kind = "document", thumb = null) {
  return { message_id, seq: message_id, name, mime: "application/octet-stream", kind, size: 10, date: 0, duration: null, thumb };
}

test("multipart archive parts become one tile and keep every message id", () => {
  const grouped = groupBrowserMedia([
    media(1, "Pack.part01.rar"), media(2, "Pack.part02.rar"), media(3, "other.bin"),
  ]);
  assert.equal(grouped.items.length, 2);
  assert.deepEqual(grouped.downloadIds.get(1), [1, 2]);
});

test("regional game builds group as explicit choices", () => {
  const grouped = groupBrowserMedia([media(1, "Game [USA].iso"), media(2, "Game [Europe].iso")]);
  assert.equal(grouped.items.length, 1);
  assert.deepEqual(grouped.versions.get(1)?.map((item) => item.message_id), [1, 2]);
});

test("a nearby named cover is associated and hidden from the file tiles", () => {
  const grouped = groupBrowserMedia([
    media(10, "Game.iso"), media(12, "Game cover.jpg", "photo", "data:image/jpeg;base64,AA=="),
  ]);
  assert.equal(grouped.items.length, 1);
  assert.equal(grouped.covers.get(10), 12);
});

import assert from "node:assert/strict";
import { test } from "node:test";
import { forget, recent, recentDocuments, recentProjects, remember, withFront } from "../src/recent.ts";

test("what was open last comes first, and only once", () => {
  assert.deepEqual(withFront(["/a/1", "/a/2"], "/a/2"), ["/a/2", "/a/1"]);
  assert.deepEqual(withFront(["/a/1"], "Sheet1.SchDoc"), ["/a/1"], "it was never saved");
  for (let i = 0; i < 40; i++) remember(`/a/${i}.SchDoc`);
  remember("C:\\work\\Board.PrjPcb");
  assert.equal(recent.value.length, 30);
  assert.deepEqual(recentProjects(), ["C:\\work\\Board.PrjPcb"]);
  assert.equal(recentDocuments()[0], "/a/39.SchDoc");
  assert.equal(recentDocuments().length, 9);
  forget("/a/39.SchDoc");
  assert.equal(recentDocuments()[0], "/a/38.SchDoc");
});

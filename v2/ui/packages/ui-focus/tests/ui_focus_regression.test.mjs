import test from "node:test";
import assert from "node:assert/strict";

import { createFocusState, handleKey } from "../src/index.ts";

for (const key of ["Right", "Select"]) {
  test(`handleKey(${key}) stays in rail when sections is empty`, () => {
    const initial = createFocusState({ sections: [] });
    const result = handleKey(initial, key);

    assert.equal(result.state.activePane, "rail");
    assert.equal(result.command, null);
  });

  test(`handleKey(${key}) stays in rail when active section has no items`, () => {
    const initial = createFocusState({ sections: [{ id: "empty", items: [] }] });
    const result = handleKey(initial, key);

    assert.equal(result.state.activePane, "rail");
    assert.equal(result.command, null);
  });
}
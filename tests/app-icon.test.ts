import assert from "node:assert/strict";
import test from "node:test";
import {
  APP_ICONS,
  DEFAULT_APP_ICON,
  appIconById,
  chooseAppIcon,
  currentAppIcon,
  isAppIconId,
  subscribeAppIcon,
} from "../src/services/appIcon.ts";

test("Spark is the default icon and comes first", () => {
  assert.equal(DEFAULT_APP_ICON, "spark");
  assert.equal(APP_ICONS[0].id, "spark");
  assert.equal(currentAppIcon(), "spark");
});

test("the classic icon is still offered", () => {
  assert.ok(isAppIconId("classic"));
  assert.equal(appIconById("classic").src, "/nova-logo.png");
});

test("only known icon ids are accepted", () => {
  assert.ok(isAppIconId("badge"));
  assert.ok(!isAppIconId("../etc/passwd"));
  assert.ok(!isAppIconId(""));
  assert.ok(!isAppIconId(null));
});

test("choosing an icon updates the current icon and tells listeners", () => {
  let calls = 0;
  const stop = subscribeAppIcon(() => calls++);
  chooseAppIcon("glow");
  assert.equal(currentAppIcon(), "glow");
  chooseAppIcon("nope" as never);
  assert.equal(currentAppIcon(), "glow");
  stop();
  chooseAppIcon("spark");
  assert.equal(calls, 1);
  assert.equal(currentAppIcon(), "spark");
});

test("every icon id is unique and has an image", () => {
  const ids = new Set(APP_ICONS.map((icon) => icon.id));
  assert.equal(ids.size, APP_ICONS.length);
  for (const icon of APP_ICONS) assert.ok(icon.src.startsWith("/"));
});

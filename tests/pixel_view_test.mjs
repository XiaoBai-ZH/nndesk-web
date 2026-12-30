// @author kongweiguang
import { test } from "node:test";
import { strict as assert } from "node:assert";
import { readFileSync } from "node:fs";
import { pointerToUnitCoord } from "../web/input_ime.js";
import { nativeCanvasSize, centeredScroll } from "../web/pixel_view.js";

test("按屏幕物理像素显示，浏览器缩放与 Retina 不重复放大", () => {
  for (const ratio of [0.8, 1, 1.25, 1.5, 2, 3]) {
    const size = nativeCanvasSize(2560, 1440, ratio);
    assert.equal(size.width * ratio, 2560);
    assert.equal(size.height * ratio, 1440);
  }
  assert.deepEqual(nativeCanvasSize(1920, 1080, 0), {width:1920, height:1080});
  assert.equal(nativeCanvasSize(0, 0, 2), null);
});

test("窗口缩小或画面超出时，显示区域居中，画布边缘可达且点击坐标仍然准确", () => {
  assert.equal(centeredScroll(800, 1204), 0);
  const left = centeredScroll(2560, 1204);
  const top = centeredScroll(1440, 768);
  const canvas = {width:2560, height:1440, getBoundingClientRect: () =>
    ({left:-left, top:48-top, width:2560, height:1440})};
  assert.deepEqual(pointerToUnitCoord({clientX:602, clientY:432}, canvas), {x:.5, y:.5});
  canvas.getBoundingClientRect = () => ({left:-1356, top:-624, width:2560, height:1440});
  assert.deepEqual(pointerToUnitCoord({clientX:1204, clientY:816}, canvas), {x:1, y:1});
});

test("本地视图默认关闭，控制菜单、画布、离线外壳同时包含该功能", () => {
  const source = (name) => readFileSync(new URL("../web/" + name, import.meta.url), "utf8");
  assert.match(source("index.html"), /id="menu-native-pixels" aria-pressed="false"/);
  assert.match(source("index.html"), /id="pixel-viewport"[^>]*>\s*<canvas id="remote-canvas"/);
  assert.match(source("sw.js"), /"\.\/pixel_view\.js"/);
});

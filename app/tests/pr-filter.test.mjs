import assert from "node:assert/strict";
import { register } from "node:module";
import test from "node:test";

register("./ts-resolution-loader.mjs", import.meta.url);

const key = "gitgrove.layout.v1";
const backing = new Map();
Object.defineProperty(globalThis, "localStorage", {
	value: {
		getItem: (k) => backing.get(k) ?? null,
		setItem: (k, value) => backing.set(k, value),
	},
	configurable: true,
});

// 重新加载 store 模块，模拟关闭应用后只保留磁盘上的设置。
let launch = 0;
async function start() {
	return (await import("../src/store.ts?launch=" + ++launch)).useStore;
}

test("PR 筛选：旧设置或无效值回退到开放，不影响其他偏好", async () => {
	for (const prFilter of [undefined, null, "merged", 1]) {
		backing.set(key, JSON.stringify({ prFilter, groupBy: "status" }));
		const store = await start();
		assert.equal(store.getState().layout.prFilter, "open");
		assert.equal(store.getState().layout.groupBy, "status");
	}
});

test("PR 筛选：跨项目、关联跳转、修改布局和重启后保留最后选择", async () => {
	backing.clear();
	let store = await start();
	for (const prFilter of ["closed", "all", "open"]) {
		store.setState({ projects: [{ id: "p1" }, { id: "p2" }] });
		const s = store.getState();
		s.openProject("p1");
		s.setLayout({ prFilter });
		s.setWorkItemFocus({ type: "pr", pid: "p1", number: 3 });
		s.openProject("p2");
		s.setLayout({ sidebarWidth: 304 });
		assert.equal(store.getState().layout.prFilter, prFilter);
		store = await start();
		assert.equal(store.getState().layout.prFilter, prFilter);
		assert.equal(store.getState().layout.sidebarWidth, 304);
		assert.equal(store.getState().workItemFocus, null);
	}
});

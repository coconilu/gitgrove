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

test("只有 PR 偏好的旧版设置升级后，Issues 默认开放，PR 保持原选择", async () => {
	backing.set(key, JSON.stringify({ prFilter: "closed", groupBy: "status" }));
	const store = await start();
	assert.equal(store.getState().layout.issueFilter, "open");
	assert.equal(store.getState().layout.prFilter, "closed");
	assert.equal(store.getState().layout.groupBy, "status");
});

test("任一筛选值无效时，仅该页回退到开放", async () => {
	for (const invalid of [undefined, null, "merged", 1]) {
		for (const [bad, good] of [
			["issueFilter", "prFilter"],
			["prFilter", "issueFilter"],
		]) {
			backing.set(key, JSON.stringify({ [bad]: invalid, [good]: "all" }));
			const { layout } = (await start()).getState();
			assert.equal(layout[bad], "open");
			assert.equal(layout[good], "all");
		}
	}
});

test("Issues 和 PR 筛选跨项目、关联跳转、修改布局和重启后分别保留", async () => {
	backing.clear();
	let store = await start();
	for (const [issueFilter, prFilter] of [
		["closed", "all"],
		["all", "open"],
		["open", "closed"],
	]) {
		store.setState({ projects: [{ id: "p1" }, { id: "p2" }] });
		const s = store.getState();
		s.openProject("p1");
		s.setLayout({ issueFilter });
		s.setWorkItemFocus({ type: "issue", pid: "p1", number: 2 });
		s.openProject("p2");
		assert.equal(store.getState().layout.issueFilter, issueFilter);
		s.setLayout({ prFilter });
		s.setWorkItemFocus({ type: "pr", pid: "p2", number: 3 });
		s.openProject("p1");
		s.setLayout({ sidebarWidth: 304 });
		assert.equal(store.getState().layout.prFilter, prFilter);
		store = await start();
		assert.equal(store.getState().layout.issueFilter, issueFilter);
		assert.equal(store.getState().layout.prFilter, prFilter);
		assert.equal(store.getState().layout.sidebarWidth, 304);
		assert.equal(store.getState().workItemFocus, null);
	}
});

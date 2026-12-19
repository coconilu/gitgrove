import assert from "node:assert/strict";
import { register } from "node:module";
import test from "node:test";
import {
	boardProjectPaths,
	EMPTY_FILTER,
	filterItems,
	syncBoardProjects,
	syncTargets,
} from "../src/components/pm/model.ts";
import { TAB_LABELS, TABS } from "../src/navigation.ts";
import { patchLines } from "../src/patch.ts";
import { activityDays } from "../src/worktree.ts";

register("./ts-resolution-loader.mjs", import.meta.url);
const { useStore } = await import("../src/store.ts");
const project = (id, repo) => ({
	id,
	localPath: "/code/" + id,
	checkouts: [],
	providerIdentity: repo ? { provider: "github", owner: "demo", repo } : null,
});
const projects = [
	project("app", "atlas"),
	project("other", "docs"),
	project("copy", "ATLAS"),
	project("local"),
];

test("启动并行读取本地项目，认证慢时可先选择工作树且不会被打断", async (t) => {
	const original = globalThis.window;
	t.after(() => {
		globalThis.window = original;
	});
	const auth = Promise.withResolvers();
	const called = [];
	globalThis.window = {
		__TAURI_INTERNALS__: {
			invoke: async (cmd) => {
				called.push(cmd);
				if (cmd === "auth_status") return auth.promise;
				if (cmd === "list_projects") return projects;
				throw new Error(cmd);
			},
		},
	};
	const pending = useStore.getState().init();
	await new Promise((resolve) => setImmediate(resolve));
	assert.deepEqual(called.sort(), ["auth_status", "list_projects"]);
	assert.equal(useStore.getState().projects.length, 4);
	assert.equal(useStore.getState().authLoaded, false);
	useStore.getState().openProject("local");
	useStore
		.getState()
		.openDialog({ kind: "confirm", title: "本地操作", onSubmit() {} });
	auth.reject(new Error("offline"));
	await pending;
	assert.equal(useStore.getState().authLoaded, true);
	assert.equal(useStore.getState().sel.pid, "local");
	assert.equal(useStore.getState().dialog.title, "本地操作");
});

test("任务看板不占用项目页签，仓库筛选涵盖空项目及历史卡片", () => {
	assert.equal(TABS.includes("Projects"), false);
	assert.ok(!("Projects" in TAB_LABELS));
	assert.deepEqual(
		boardProjectPaths(projects, [
			{ repoPath: "/old" },
			{ repoPath: null },
			{ repoPath: "/code/app" },
		]),
		["/code/app", "/code/copy", "/code/local", "/code/other", "/old"],
	);
	const items = [
		{
			title: "任务",
			body: "",
			repoPath: "/code/other",
			githubRef: "demo/docs#41",
		},
	];
	for (const search of ["other", "#41", "DOCS"])
		assert.deepEqual(filterItems(items, { ...EMPTY_FILTER, search }), items);
});

test("全局同步去重同名远端，选定仓库时只同步该项目，本地项目不发请求", () => {
	assert.deepEqual(
		syncTargets(projects, null).map((p) => p.id),
		["app", "other"],
	);
	assert.deepEqual(
		syncTargets(projects, "/code/copy").map((p) => p.id),
		["copy"],
	);
	assert.deepEqual(syncTargets(projects, "/code/local"), []);
	assert.deepEqual(syncTargets(projects, "/old"), []);
});

test("同步限制并发，某一仓库失败不丢掉其他仓库已同步的结果", async () => {
	const calls = [];
	let pending = 0;
	let max = 0;
	const result = await syncBoardProjects(
		[...syncTargets(projects, null), project("third", "third")],
		{
			syncGithub: async (id) => {
				calls.push(id);
				pending++;
				max = Math.max(max, pending);
				await new Promise((r) => setImmediate(r));
				pending--;
				if (id === "other") throw new Error("403");
				return { created: 1, updated: 0, moved: 0 };
			},
		},
	);
	assert.deepEqual(calls, ["app", "other", "third"]);
	assert.equal(max, 2);
	assert.equal(result.errors.length, 1);
	assert.match(result.errors[0], /demo\/docs.*403/);
	assert.match(result.changes.message, /新增 2/);
});

test("最近 14 天使用本地零点，跨年和闰日不跳天", () => {
	for (const date of [new Date(2026, 0, 2, 9), new Date(2024, 2, 1, 18)]) {
		const days = activityDays(date);
		assert.equal(days.length, 15);
		for (const [i, ts] of days.entries())
			assert.equal(
				ts * 1000,
				new Date(
					date.getFullYear(),
					date.getMonth(),
					date.getDate() - 13 + i,
				).getTime(),
			);
	}
});

test("差异区分行号及补丁头，支持多文件、空白行和多个区块", () => {
	const patch = [
		"diff --git a/x b/x",
		"--- a/x",
		"+++ b/x",
		"@@ -5,2 +6,2 @@",
		"--- code",
		"+++ code",
		" ",
		"@@ -19 +22 @@",
		"+new",
		"diff --git a/y b/y",
		"Binary files a/y and b/y differ",
	].join("\n");
	const { rows, more } = patchLines(patch);
	assert.equal(more, false);
	assert.equal(rows[0].text, "x");
	assert.deepEqual(rows[2], { kind: "remove", text: "--- code", before: 5 });
	assert.deepEqual(rows[3], { kind: "add", text: "+++ code", after: 6 });
	assert.deepEqual(rows[4], {
		kind: "context",
		text: " ",
		before: 6,
		after: 7,
	});
	assert.equal(rows[6].after, 22);
	assert.match(rows.at(-1).text, /二进制/);
	assert.equal(patchLines(patch, 3).more, true);
});

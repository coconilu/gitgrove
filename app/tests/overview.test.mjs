import assert from "node:assert/strict";
import { register } from "node:module";
import test from "node:test";

register("./ts-resolution-loader.mjs", import.meta.url);
const { branchRun, trackingText, matchesWorkItem, prSourceCheckout } =
	await import("../src/navigation.ts");
const { useStore } = await import("../src/store.ts");
const main = { id: "main", branch: "main", isPrimary: true };
const task = { id: "wt", branch: "fix/47-login", upstream: "tracked" };
const project = {
	id: "p",
	providerIdentity: { owner: "demo", repo: "atlas" },
	checkouts: [main, task],
};

test("PR 只复用同仓库同名的开放来源分支，不把 fork 的同名分支当成当前工作树", () => {
	const pr = { state: "open", headRepo: "DEMO/atlas", headRef: task.branch };
	assert.equal(prSourceCheckout(project, pr), task);
	for (const change of [
		{ state: "closed" },
		{ headRepo: "someone/atlas" },
		{ headRepo: null },
		{ headRef: "fix/other" },
	])
		assert.equal(prSourceCheckout(project, { ...pr, ...change }), undefined);
});

test("Issue 与 PR 搜索均支持复制带井号的编号，不混入其他编号", () => {
	for (const q of ["#48", "  #48  ", "48", "csv"])
		assert.ok(matchesWorkItem("导出 CSV", 48, q));
	assert.ok(!matchesWorkItem("关联 #48", 148, "#48"));
});

test("仅已跟踪的 0/0 显示为已同步，缺失或未知上游不得当作同步", () => {
	const stats = { ahead: 0, behind: 0 };
	for (const [upstream, text] of [
		["tracked", "已同步"],
		["noUpstream", "未设置上游"],
		["gone", "上游已删除"],
		["detached", "分离 HEAD"],
		["unknown", "同步状态未知"],
		[undefined, "同步状态未知"],
	])
		assert.equal(trackingText({ ...stats, upstream }), text);
	assert.equal(
		trackingText({ upstream: "tracked", ahead: 2, behind: 1 }),
		"领先 2 个提交 · 落后 1 个提交",
	);
});

test("主干通过与当前任务失败共存，路径复用也不继承旧分支的结果", async (t) => {
	const original = globalThis.window;
	t.after(() => {
		globalThis.window = original;
	});
	const run = (branch, conclusion) => ({
		branch,
		status: "completed",
		conclusion,
		runNumber: 128,
	});
	const pending = [];
	globalThis.window = {
		__TAURI_INTERNALS__: {
			invoke: (cmd, { branch }) => {
				assert.equal(cmd, "latest_run_for_branch");
				return new Promise((resolve) => pending.push({ branch, resolve }));
			},
		},
	};
	useStore.setState({ projects: [project], auth: { loggedIn: true }, ci: {} });
	const stale = useStore.getState().refreshCi(project);
	const latest = useStore.getState().refreshCi(project);
	for (const req of pending.slice(2))
		req.resolve(run(req.branch, req.branch === "main" ? "success" : "failure"));
	await latest;
	for (const req of pending.slice(0, 2))
		req.resolve(run(req.branch, "success"));
	await stale;
	const { ci } = useStore.getState();
	assert.equal(branchRun(ci, main).status, "ok");
	assert.equal(branchRun(ci, task).status, "fail");
	assert.equal(branchRun(ci, task).run.runNumber, 128);
	assert.equal(branchRun(ci, { ...task, branch: "new" }), undefined);
	globalThis.window.__TAURI_INTERNALS__.invoke = async () =>
		run("main", "success");
	await useStore.getState().refreshCi(project);
	assert.equal(branchRun(useStore.getState().ci, task).status, "unknown");
});

test("窄屏打开改动、预览文件后自动收起，不覆盖宽屏偏好", () => {
	useStore.setState({
		projects: [project],
		compact: true,
		filesOverlay: false,
	});
	useStore.getState().setLayout({ filesOpen: false });
	useStore.getState().showFiles("changes");
	assert.equal(useStore.getState().filesOverlay, true);
	assert.equal(useStore.getState().layout.filesOpen, false);
	useStore
		.getState()
		.setSel({ kind: "file", co: task.id, key: "wt/src/site.ts" });
	assert.equal(useStore.getState().filesOverlay, false);
	useStore.setState({ compact: false });
	useStore.getState().showFiles("all");
	assert.equal(useStore.getState().layout.filesOpen, true);
	assert.equal(useStore.getState().filesView, "all");
});

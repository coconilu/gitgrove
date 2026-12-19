import type {
	BranchRun,
	CheckoutInfo,
	CiStatus,
	PrInfo,
	Project,
	RunInfo,
	Selection,
	Tracking,
} from "./types";

export const TABS = [
	"Overview",
	"Worktrees & Branches",
	"Issues",
	"Pull Requests",
	"Projects",
	"Actions",
] as const;
export const TAB_LABELS: Record<string, string> = {
	Overview: "概览",
	"Worktrees & Branches": "工作树与分支",
	Issues: "Issues",
	"Pull Requests": "Pull Requests",
	Projects: "任务看板",
	Actions: "Actions",
};
export type Visit = { sel: Selection; tab: string };
export type Navigation = {
	sel: Selection | null;
	tab: string;
	visits: Record<string, Visit>;
};

export function selectionProject(
	projects: Project[],
	selection: Selection | null,
) {
	if (!selection) return undefined;
	if (selection.kind === "project")
		return projects.find((p) => p.id === selection.pid);
	const cid = selection.kind === "file" ? selection.co : selection.cid;
	return projects.find((p) => p.checkouts.some((c) => c.id === cid));
}

export function navigate(
	projects: Project[],
	state: Navigation,
	sel: Selection | null,
): Navigation {
	const previous = selectionProject(projects, state.sel);
	const next = selectionProject(projects, sel);
	const visits = { ...state.visits };
	if (previous && state.sel)
		visits[previous.id] = { sel: state.sel, tab: state.tab };
	const tab =
		next && next.id !== previous?.id
			? (visits[next.id]?.tab ?? "Overview")
			: state.tab;
	if (next && sel) visits[next.id] = { sel, tab };
	return { sel, tab, visits };
}

export function projectVisit(
	projects: Project[],
	visits: Record<string, Visit>,
	pid: string,
): Visit {
	const saved = visits[pid];
	if (saved && selectionProject(projects, saved.sel)?.id === pid) return saved;
	return { sel: { kind: "project", pid }, tab: saved?.tab ?? "Overview" };
}

export function previewParent(sel: Selection | null): Selection | null {
	return sel?.kind === "file" ? { kind: "checkout", cid: sel.co } : sel;
}

export function ciStatus(run: RunInfo | null): CiStatus {
	if (!run) return "none";
	if (run.status !== "completed") return "run";
	if (run.conclusion === "success") return "ok";
	if (
		["failure", "timed_out", "action_required", "startup_failure"].includes(
			run.conclusion ?? "",
		)
	)
		return "fail";
	if (run.conclusion === "cancelled") return "cancelled";
	if (run.conclusion === "skipped") return "skipped";
	return "unknown";
}

export const CI_LABELS: Record<string, string> = {
	ok: "运行通过",
	run: "运行中",
	fail: "运行失败",
	none: "暂无运行",
	cancelled: "已取消",
	skipped: "已跳过",
	unknown: "状态未知",
};

// 工作树路径可复用，按目录命中缓存后仍须核对分支。
export function branchRun(ci: Record<string, BranchRun>, c: CheckoutInfo) {
	const entry = ci[c.id];
	return entry?.branch === c.branch ? entry : undefined;
}

// Issue 工作树在创建 PR 后保留来源任务。同名 fork 分支不能指向本地工作树。
export function prSourceCheckout(p: Project, pr: PrInfo) {
	const gh = p.providerIdentity;
	if (
		!gh ||
		pr.state !== "open" ||
		pr.headRepo?.toLowerCase() !== (gh.owner + "/" + gh.repo).toLowerCase()
	)
		return;
	return p.checkouts.find((c) => c.branch === pr.headRef);
}

export function matchesWorkItem(title: string, number: number, query: string) {
	const q = query.trim().toLowerCase();
	if (/^#\d+$/.test(q)) return q === "#" + number;
	return (title + " " + number).toLowerCase().includes(q);
}

export function trackingText(t: Tracking) {
	switch (t.upstream) {
		case "tracked":
			return (
				[
					t.ahead > 0 && `领先 ${t.ahead} 个提交`,
					t.behind > 0 && `落后 ${t.behind} 个提交`,
				]
					.filter(Boolean)
					.join(" · ") || "已同步"
			);
		case "noUpstream":
			return "未设置上游";
		case "gone":
			return "上游已删除";
		case "detached":
			return "分离 HEAD";
		default:
			return "同步状态未知";
	}
}

export function worktreePath(localPath: string, branch: string) {
	const clean = localPath.replaceAll("\\", "/").replace(/\/$/, "");
	const slug =
		branch
			.replace(/[^a-zA-Z0-9]+/g, "-")
			.toLowerCase()
			.replace(/^-|-$/g, "")
			.slice(0, 40) || "wt";
	return clean + ".worktrees/" + slug;
}

export function findCheckout(
	projects: Project[],
	cid: string,
): { p: Project; c: CheckoutInfo } | null {
	for (const p of projects)
		for (const c of p.checkouts) if (c.id === cid) return { p, c };
	return null;
}
export function activeCheckout(
	projects: Project[],
	sel: Selection | null,
): { p: Project; c: CheckoutInfo } | null {
	if (!sel) return null;
	if (sel.kind === "checkout") return findCheckout(projects, sel.cid);
	if (sel.kind === "file") return findCheckout(projects, sel.co);
	const p = projects.find((x) => x.id === sel.pid);
	const c = p?.checkouts.find((x) => x.isPrimary);
	return p && c ? { p, c } : null;
}

import type {
	BranchRun,
	CheckoutInfo,
	PrInfo,
	Project,
	Tracking,
} from "./types";

/** 最近 14 个本地自然日的起点，最后一项为明天零点（不含）。 */
export function activityDays(now: Date) {
	return Array.from(
		{ length: 15 },
		(_, i) =>
			new Date(
				now.getFullYear(),
				now.getMonth(),
				now.getDate() - 13 + i,
			).getTime() / 1000,
	);
}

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

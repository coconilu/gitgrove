import { create } from "zustand";
import * as api from "./api";
import {
	ciStatus,
	navigate,
	previewParent,
	projectVisit,
	selectionProject,
	type Visit,
} from "./navigation";
import type {
	AuthState,
	BranchRun,
	CheckoutInfo,
	Project,
	RepoInfo,
	Selection,
	StatusMap,
} from "./types";

export interface DialogField {
	name: string;
	label: string;
	type?: "text" | "select" | "textarea" | "number";
	defaultValue?: string;
	required?: boolean;
	options?: string[];
	help?: string;
}
export interface DialogState {
	kind: "prompt" | "confirm";
	title: string;
	message?: string;
	placeholder?: string;
	defaultValue?: string;
	okText?: string;
	danger?: boolean;
	secondaryText?: string;
	fields?: DialogField[];
	describe?: (value: string, values: Record<string, string>) => string;
	validate?: (value: string, values: Record<string, string>) => string | null;
	onSubmit: (
		value: string,
		values: Record<string, string>,
	) => void | Promise<void>;
	onSecondary?: () => void | Promise<void>;
}
type WorkItemFilter = "open" | "closed" | "all";
type Layout = {
	sidebarOpen: boolean;
	filesOpen: boolean;
	sidebarWidth: number;
	filesWidth: number;
	/** 持久化展开中的项目 id：缺省（未记录）即收起，坏数据整体丢弃。 */
	expandedProjects: string[];
	groupBy: "repo" | "status";
	issueFilter: WorkItemFilter;
	prFilter: WorkItemFilter;
};
const initialWidth = typeof window === "undefined" ? 1280 : window.innerWidth;
const defaultLayout: Layout = {
	sidebarOpen: true,
	filesOpen: true,
	sidebarWidth: Math.round(Math.min(320, Math.max(240, initialWidth * 0.194))),
	filesWidth: Math.round(Math.min(360, Math.max(260, initialWidth * 0.215))),
	expandedProjects: [],
	groupBy: "repo",
	issueFilter: "open",
	prFilter: "open",
};
// Issues 沿用 PR 的三个状态值，两个偏好分别校验、独立回退。
export function readPrFilter(value: unknown): WorkItemFilter {
	return value === "closed" || value === "all" ? value : "open";
}
/** 展开记录 → 持久化的展开 id 集合（顺序稳定，去重）。 */
export function expandedIds(expanded: Record<string, boolean>): string[] {
	return [...new Set(Object.keys(expanded).filter((id) => expanded[id]))];
}
/** 展开记录按当前项目列表归并：只保留仍存在的展开项，缺省语义为收起。 */
export function normalizeExpanded(
	expanded: Record<string, boolean>,
	projectIds: readonly string[],
): Record<string, boolean> {
	const next: Record<string, boolean> = {};
	for (const id of projectIds) if (expanded[id]) next[id] = true;
	return next;
}
export function readExpandedProjects(value: unknown): string[] {
	return Array.isArray(value) && value.every((id) => typeof id === "string")
		? [...new Set(value as string[])]
		: [];
}
function readLayout(): Layout {
	try {
		const value = JSON.parse(
			localStorage.getItem("gitgrove.layout.v1") ?? "{}",
		);
		return {
			sidebarOpen:
				typeof value.sidebarOpen === "boolean" ? value.sidebarOpen : true,
			filesOpen:
				typeof value.filesOpen === "boolean"
					? value.filesOpen
					: defaultLayout.filesOpen,
			sidebarWidth: Number.isFinite(value.sidebarWidth)
				? Math.min(340, Math.max(200, value.sidebarWidth))
				: defaultLayout.sidebarWidth,
			filesWidth: Number.isFinite(value.filesWidth)
				? Math.min(420, Math.max(240, value.filesWidth))
				: defaultLayout.filesWidth,
			expandedProjects: readExpandedProjects(value.expandedProjects),
			groupBy: value.groupBy === "status" ? "status" : "repo",
			issueFilter: readPrFilter(value.issueFilter),
			prFilter: readPrFilter(value.prFilter),
		};
	} catch {
		return defaultLayout;
	}
}
interface AppState {
	auth: AuthState | null;
	authLoaded: boolean;
	view: "projects" | "github";
	sel: Selection | null;
	tab: string;
	visits: Record<string, Visit>;
	layout: Layout;
	groupBy: "repo" | "status";
	projects: Project[];
	expanded: Record<string, boolean>;
	projectsLoading: boolean;
	projectsError: string;
	myRepos: RepoInfo[] | null;
	reposLoading: boolean;
	reposError: string;
	ci: Record<string, BranchRun>;
	filesView: "all" | "changes";
	compact: boolean;
	filesOverlay: boolean;
	hideFiles: () => void;
	showFiles: (view: "all" | "changes") => void;
	statusMaps: Record<string, StatusMap>;
	statusErrors: Record<string, string>;
	cloneProgress: string | null;
	toastMsg: string;
	dialog: (DialogState & { instanceId: number }) | null;
	workItemFocus: { pid: string; number: number; type: "issue" | "pr" } | null;
	init: () => Promise<void>;
	reloadAuth: () => Promise<void>;
	refreshProjects: (keepSel?: boolean) => Promise<void>;
	refreshMyRepos: () => Promise<void>;
	refreshCi: (p: Project) => Promise<void>;
	refreshStatusMap: (c: CheckoutInfo) => Promise<void>;
	setView: (v: "projects" | "github") => void;
	setSel: (s: Selection | null) => void;
	openProject: (pid: string) => void;
	returnToProject: () => void;
	setTab: (tab: string) => void;
	setLayout: (layout: Partial<Layout>) => void;
	setGroupBy: (g: "repo" | "status") => void;
	setAllExpanded: (value: boolean) => void;
	setWorkItemFocus: (f: AppState["workItemFocus"]) => void;
	toggleProject: (pid: string) => void;
	setCloneProgress: (s: string | null) => void;
	toast: (msg: string) => void;
	openDialog: (dialog: DialogState) => void;
	closeDialog: () => void;
}
let toastTimer: ReturnType<typeof setTimeout> | undefined;
let dialogInstance = 0;
let projectsRequest = 0;
let authRequest = 0;
let reposRequest = 0;
const ciRequests = new Map<string, number>();
const statusRequests = new Map<string, number>();
const initialLayout = readLayout();
export const useStore = create<AppState>((set, get) => ({
	auth: null,
	authLoaded: false,
	view: "projects",
	sel: null,
	tab: "Overview",
	visits: {},
	layout: initialLayout,
	groupBy: initialLayout.groupBy,
	projects: [],
	expanded: Object.fromEntries(
		initialLayout.expandedProjects.map((id) => [id, true]),
	),
	myRepos: null,
	projectsLoading: false,
	projectsError: "",
	reposLoading: false,
	reposError: "",
	ci: {},
	filesView: "all",
	compact: initialWidth <= 1180,
	filesOverlay: false,
	hideFiles: () => {
		if (get().compact) set({ filesOverlay: false });
		else get().setLayout({ filesOpen: false });
	},
	showFiles: (filesView) => {
		set({ filesView, filesOverlay: get().compact });
		if (!get().compact && !get().layout.filesOpen)
			get().setLayout({ filesOpen: true });
	},
	statusMaps: {},
	statusErrors: {},
	cloneProgress: null,
	toastMsg: "",
	dialog: null,
	workItemFocus: null,
	init: async () => get().reloadAuth(),
	reloadAuth: async () => {
		// 本地项目不依赖 GitHub。等两边都完成再决定是否展示登录页。
		const request = ++authRequest;
		const projects = get().refreshProjects();
		const auth = await api.authStatus().catch(() => null);
		if (request !== authRequest) return;
		if (auth?.loggedIn) {
			set({ auth });
			void get().refreshMyRepos();
		} else {
			reposRequest++;
			set({
				auth,
				myRepos: null,
				ci: {},
				reposLoading: false,
				dialog: get().authLoaded ? null : get().dialog,
			});
		}
		await projects;
		if (request === authRequest) set({ authLoaded: true });
	},
	refreshProjects: async (keepSel = true) => {
		const request = ++projectsRequest;
		set({ projectsLoading: true, projectsError: "" });
		try {
			const projects = await api.listProjects();
			if (request !== projectsRequest) return;
			// 缺省即收起：归并掉已卸载项目的 stale key，并把存活的展开项回写持久化
			const expanded = normalizeExpanded(
				get().expanded,
				projects.map((p) => p.id),
			);
			set({ projects, expanded });
			get().setLayout({ expandedProjects: expandedIds(expanded) });
			const sel = get().sel;
			if (!keepSel || !selectionProject(projects, sel))
				get().setSel(
					projects.length ? { kind: "project", pid: projects[0].id } : null,
				);
		} catch (error) {
			if (request === projectsRequest) set({ projectsError: String(error) });
		} finally {
			if (request === projectsRequest) set({ projectsLoading: false });
		}
	},
	refreshMyRepos: async () => {
		const request = ++reposRequest;
		set({ reposLoading: true, reposError: "" });
		try {
			const myRepos = await api.listMyRepos();
			if (request === reposRequest) set({ myRepos });
		} catch (error) {
			if (request === reposRequest) set({ reposError: String(error) });
		} finally {
			if (request === reposRequest) set({ reposLoading: false });
		}
	},
	refreshCi: async (p) => {
		const gh = p.providerIdentity;
		const auth = get().auth;
		if (!gh || !auth?.loggedIn) return;
		const request = (ciRequests.get(p.id) ?? 0) + 1;
		ciRequests.set(p.id, request);
		const current = () =>
			ciRequests.get(p.id) === request &&
			get().auth === auth &&
			get().projects.includes(p);
		// 小批并行，避免串行瀑布，也不同时请求所有仓库。
		for (let i = 0; i < p.checkouts.length && current(); i += 4)
			await Promise.all(
				p.checkouts.slice(i, i + 4).map(async (co) => {
					const branch = co.branch;
					if (!branch || co.upstream === "detached") return;
					let entry: BranchRun;
					try {
						const run = await api.latestRunForBranch(gh.owner, gh.repo, branch);
						if (run && run.branch !== branch)
							throw new Error("运行记录与当前分支不匹配");
						entry = { branch, run, status: ciStatus(run) };
					} catch (error) {
						entry = {
							branch,
							run: null,
							status: "unknown",
							error: String(error),
						};
					}
					if (current()) set((s) => ({ ci: { ...s.ci, [co.id]: entry } }));
				}),
			);
	},
	refreshStatusMap: async (co) => {
		const request = (statusRequests.get(co.id) ?? 0) + 1;
		statusRequests.set(co.id, request);
		try {
			const map = await api.checkoutStatus(co.path);
			if (request !== statusRequests.get(co.id)) return;
			set((s) => ({
				statusMaps: { ...s.statusMaps, [co.id]: map },
				statusErrors: { ...s.statusErrors, [co.id]: "" },
			}));
		} catch (error) {
			if (request !== statusRequests.get(co.id)) return;
			set((s) => ({
				statusErrors: { ...s.statusErrors, [co.id]: String(error) },
			}));
		}
	},
	setView: (view) => set({ view, filesOverlay: false }),
	setSel: (sel) => {
		set((s) => ({
			...navigate(s.projects, s, sel),
			workItemFocus: null,
			filesOverlay: false,
		}));
		if (sel?.kind === "checkout") {
			const p = selectionProject(get().projects, sel);
			if (p && !get().expanded[p.id]) get().toggleProject(p.id);
		}
	},
	openProject: (pid) =>
		set((s) => {
			const current = selectionProject(s.projects, s.sel);
			const visit =
				current?.id === pid && s.sel
					? { sel: s.sel, tab: s.tab }
					: projectVisit(s.projects, s.visits, pid);
			return {
				...navigate(s.projects, s, visit.sel),
				tab: visit.tab,
				view: "projects",
				workItemFocus: null,
			};
		}),
	returnToProject: () => get().setSel(previewParent(get().sel)),
	setTab: (tab) =>
		set((s) => {
			const sel = previewParent(s.sel);
			const next = navigate(s.projects, s, sel);
			const p = selectionProject(s.projects, sel);
			return {
				...next,
				tab,
				visits:
					p && sel ? { ...next.visits, [p.id]: { sel, tab } } : next.visits,
				workItemFocus: null,
			};
		}),
	setWorkItemFocus: (workItemFocus) => set({ workItemFocus }),
	setLayout: (patch) =>
		set((s) => {
			const layout = { ...s.layout, ...patch };
			try {
				localStorage.setItem("gitgrove.layout.v1", JSON.stringify(layout));
			} catch {
				/* 会话内仍可使用 */
			}
			return { layout };
		}),
	setGroupBy: (groupBy) => {
		set({ groupBy });
		get().setLayout({ groupBy });
	},
	setAllExpanded: (value) => {
		const expanded = value
			? Object.fromEntries(get().projects.map((p) => [p.id, true]))
			: {};
		set({ expanded });
		get().setLayout({ expandedProjects: expandedIds(expanded) });
	},
	toggleProject: (pid) => {
		const expanded = {
			...get().expanded,
			[pid]: !(get().expanded[pid] ?? false),
		};
		set({ expanded });
		get().setLayout({ expandedProjects: expandedIds(expanded) });
	},
	setCloneProgress: (cloneProgress) => set({ cloneProgress }),
	toast: (toastMsg) => {
		set({ toastMsg });
		if (toastTimer) clearTimeout(toastTimer);
		toastTimer = setTimeout(() => set({ toastMsg: "" }), 5000);
	},
	openDialog: (dialog) =>
		set({ dialog: { ...dialog, instanceId: ++dialogInstance } }),
	closeDialog: () => set({ dialog: null }),
}));

export { activeCheckout, findCheckout } from "./navigation";

// —— 资源会话缓存（SWR）——
// 供 useResource 实现「先显示上次结果，后台刷新再更新」。缓存按资源 key 隔离，
// key 一律以 projectId 开头，因此数据天然按项目隔离；只存在内存里，重启应用即清空。

export type SwrState<T> = {
	data: T | null;
	error: string;
	loading: boolean; // 没有可显示的数据，正在等待首次加载
	refreshing: boolean; // 正在显示旧数据，同时后台刷新中
};

const resourceCache = new Map<string, unknown>();
// 每个 key 的请求序号：迟到的旧响应不得覆盖新结果，也不得写入缓存
const resourceRequest = new Map<string, number>();

export function peekSwr<T>(key: string): T | undefined {
	return resourceCache.has(key) ? (resourceCache.get(key) as T) : undefined;
}

/** 乐观变更写入缓存（swrFetch 的写路径）：拖拽/新建等尚未重新拉取的本地状态
 * 也进缓存，切走页签再回来时立即看到最新内容，而不是上一次拉取的旧快照 */
export function pokeSwr<T>(key: string, value: T) {
	resourceCache.set(key, value);
}

/** 使某 key 的在途请求作废（请求序号 +1）：其迟到响应既不通知调用方也不写缓存，
 * 只影响该 key 之后发起的新请求序号。本地乐观变更开始时调用，防止变更前发出的
 * 旧读在变更结束后落地、覆盖乐观状态（判定按「请求发出时刻」而非「到达时刻」） */
export function invalidateSwr(key: string) {
	resourceRequest.set(key, (resourceRequest.get(key) ?? 0) + 1);
}

export function resetSwrCache() {
	resourceCache.clear();
	resourceRequest.clear();
}

export function swrFetch<T>(opts: {
	key: string;
	cache: boolean;
	load: () => Promise<T>;
	emit: (state: SwrState<T>) => void;
}): () => void {
	const cached = opts.cache ? peekSwr<T>(opts.key) : undefined;
	const initial: SwrState<T> =
		cached !== undefined
			? { data: cached, error: "", loading: false, refreshing: true }
			: { data: null, error: "", loading: true, refreshing: false };
	opts.emit(initial);
	const request = (resourceRequest.get(opts.key) ?? 0) + 1;
	resourceRequest.set(opts.key, request);
	let cancelled = false;
	Promise.resolve()
		.then(opts.load)
		.then(
			(data) => {
				if (resourceRequest.get(opts.key) !== request) return;
				// 组件已卸载（如切走页签）时仍写入缓存，下次进入可直接显示新结果
				if (opts.cache) resourceCache.set(opts.key, data);
				if (!cancelled)
					opts.emit({ data, error: "", loading: false, refreshing: false });
			},
			(error) => {
				if (resourceRequest.get(opts.key) !== request || cancelled) return;
				// 刷新失败：保留旧数据，错误交给调用方提示
				opts.emit({
					data: initial.data,
					error: String(error),
					loading: false,
					refreshing: false,
				});
			},
		);
	return () => {
		cancelled = true;
	};
}

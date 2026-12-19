import { invoke } from "@tauri-apps/api/core";
import type { Tracking } from "./types";

// 分支同步（issue #42）：fetch 刷新 remote-tracking 引用，pull 仅快进
// 对应 projects.rs 的 fetch_project / pull_checkout（command 注册见 lib.rs）

/** git fetch --all --prune：让「已同步」与分支列表反映远端真实状态 */
export const fetchProject = (projectId: string) =>
	invoke<void>("fetch_project", { projectId });

/** git pull --ff-only：分叉不能快进时 reject，错误为 git 原文，直接 toast 展示 */
export const pullCheckout = (path: string) =>
	invoke<Tracking>("pull_checkout", { path });

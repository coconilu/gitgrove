import { getVersion } from "@tauri-apps/api/app";
import { Channel, invoke } from "@tauri-apps/api/core";
import { check } from "@tauri-apps/plugin-updater";
import { useStore } from "zustand";
import {
	createUpdateController,
	DISMISSED_UPDATES_KEY,
	type UpdateEvent,
} from "./updates";

export const updates = createUpdateController({
	getVersion,
	check: async () => {
		const update = await check({ timeout: 15_000 });
		if (!update) return null;
		return {
			version: update.version,
			close: () => update.close(),
			downloadAndInstall: (notify) =>
				invoke<void>("install_update", {
					rid: update.rid,
					onEvent: new Channel<UpdateEvent>(notify),
				}),
		};
	},
	readDismissed: () => localStorage.getItem(DISMISSED_UPDATES_KEY),
	writeDismissed: (value) => localStorage.setItem(DISMISSED_UPDATES_KEY, value),
});

export const useUpdates = () => useStore(updates.store);

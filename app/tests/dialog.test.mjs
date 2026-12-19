import assert from "node:assert/strict";
import { register } from "node:module";
import test from "node:test";

register("./ts-resolution-loader.mjs", import.meta.url);
const { useStore } = await import("../src/store.ts");

test("同名 PR 弹窗每次打开都有独立实例，同次操作保留实例", () => {
	const open = (number) =>
		useStore.getState().openDialog({
			kind: "prompt",
			title: "创建 Pull Request",
			fields: [{ name: "body", defaultValue: "Closes #" + number }],
			onSubmit: () => {},
		});
	open(48);
	const first = useStore.getState().dialog;
	useStore.getState().setTab("Overview");
	assert.equal(useStore.getState().dialog, first);
	useStore.getState().closeDialog();
	open(47);
	const next = useStore.getState().dialog;
	assert.notEqual(next.instanceId, first.instanceId);
	assert.equal(next.fields[0].defaultValue, "Closes #47");
});

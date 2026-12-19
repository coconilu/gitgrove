export type PatchLine = {
	kind: "file" | "hunk" | "add" | "remove" | "context" | "note";
	text: string;
	before?: number;
	after?: number;
};

// hunk 内的代码本身也可能以 +++ 或 --- 开头，先判定所在区段再解释行前缀。
export function patchLines(text: string, limit = 350) {
	const rows: PatchLine[] = [];
	let before = 0;
	let after = 0;
	let inHunk = false;
	for (const raw of text.split(/\r?\n/)) {
		if (!raw) continue;
		if (rows.length === limit) return { rows, more: true };
		if (raw.startsWith("diff --git ")) {
			inHunk = false;
			const split = raw.lastIndexOf(" b/");
			rows.push({ kind: "file", text: split < 0 ? raw : raw.slice(split + 3) });
			continue;
		}
		const match = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(raw);
		if (match) {
			before = Number(match[1]);
			after = Number(match[2]);
			inHunk = true;
			rows.push({ kind: "hunk", text: raw });
		} else if (inHunk && raw.startsWith("+")) {
			rows.push({ kind: "add", after: after++, text: raw });
		} else if (inHunk && raw.startsWith("-")) {
			rows.push({ kind: "remove", before: before++, text: raw });
		} else if (inHunk && raw.startsWith(" ")) {
			rows.push({
				kind: "context",
				before: before++,
				after: after++,
				text: raw,
			});
		} else if (!/^(index |--- |\+\+\+ )/.test(raw)) {
			rows.push({
				kind: "note",
				text: raw.startsWith("Binary files ")
					? "二进制文件，无法显示文本差异。"
					: raw,
			});
		}
	}
	return { rows, more: false };
}

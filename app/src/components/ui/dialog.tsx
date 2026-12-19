import * as DialogPrimitive from "@radix-ui/react-dialog";
import type { ComponentProps, ReactNode } from "react";
import { useRef } from "react";

export const DialogRoot = DialogPrimitive.Root;
export const DialogTrigger = DialogPrimitive.Trigger;
export const DialogClose = DialogPrimitive.Close;

/** 遮罩 + 内容，含进出场动画与焦点陷阱。样式复用 .dialog 的内部排版。 */
export function DialogContent({
	className = "",
	children,
	onOpenAutoFocus,
	onCloseAutoFocus,
	...props
}: ComponentProps<typeof DialogPrimitive.Content>) {
	// 嵌套弹窗由状态挂载时没有 Radix Trigger，优先返回原控件。
	const parent = useRef<{
		dialog: HTMLElement;
		control: HTMLElement | null;
	} | null>(null);
	return (
		<DialogPrimitive.Portal>
			<DialogPrimitive.Overlay className="ui-dialog-overlay" />
			<DialogPrimitive.Content
				className={"dialog ui-dialog-content " + className}
				onOpenAutoFocus={(e) => {
					const active = document.activeElement;
					const dialog = Array.from(
						document.querySelectorAll<HTMLElement>(
							'[role="dialog"][data-state="open"]',
						),
					)
						.filter((el) => el !== e.target)
						.at(-1);
					parent.current = dialog
						? {
								dialog,
								control:
									active instanceof HTMLElement && dialog.contains(active)
										? active
										: null,
							}
						: null;
					onOpenAutoFocus?.(e);
				}}
				onCloseAutoFocus={(e) => {
					onCloseAutoFocus?.(e);
					const target = parent.current;
					if (target?.dialog.isConnected && !e.defaultPrevented) {
						e.preventDefault();
						const trigger = target.control?.isConnected
							? target.control
							: target.dialog.querySelector<HTMLElement>(
									"button:not(:disabled)",
								);
						trigger?.focus({ preventScroll: true });
					}
				}}
				{...props}
			>
				{children}
			</DialogPrimitive.Content>
		</DialogPrimitive.Portal>
	);
}

export function DialogTitle({
	className = "",
	children,
}: {
	className?: string;
	children: ReactNode;
}) {
	return (
		<DialogPrimitive.Title asChild>
			<h3 className={className}>{children}</h3>
		</DialogPrimitive.Title>
	);
}

export function DialogDescription({
	className = "",
	children,
}: {
	className?: string;
	children: ReactNode;
}) {
	return (
		<DialogPrimitive.Description asChild>
			<div className={className}>{children}</div>
		</DialogPrimitive.Description>
	);
}

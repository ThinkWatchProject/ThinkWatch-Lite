import { useState } from "react";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogConfirm,
} from "@/ui/alert-dialog";
import { Banner } from "@/ui/banner";
import { focusSelf } from "@/ui/dialog-focus";
import { useText } from "@/i18n";
import { commonText } from "@/i18n/common.i18n";
import { errorText } from "@/i18n/core.i18n";
import type { PluginView } from "@/types";
import { pluginName } from "./defaults";
import { manifestUnknown } from "./model";
import { PluginText } from "./parts";
import { pluginsPageText } from "./PluginsPage.i18n";

/** 列表以外的地方怎么叫它：默认插件按界面语言，读不出 manifest 的是 id */
const nameOf = (p: PluginView) => (manifestUnknown(p) ? p.id : pluginName(p.id, p.name));

/**
 * 删除一个插件的确认。按下「删除」之后对话框留着、按钮转圈，直到 core 回话：成功了才关
 * （那一行随之淡出），失败了原因写在这里（和删除密钥同一个做法）。
 */
export function DeleteDialog({
  target,
  onDelete,
  onClose,
}: {
  target: PluginView;
  onDelete: () => Promise<void>;
  onClose: () => void;
}) {
  const t = useText(pluginsPageText);
  const common = useText(commonText);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);

  async function run() {
    setPending(true);
    setError(null);
    try {
      await onDelete();
      onClose();
    } catch (e) {
      setError(e);
      setPending(false);
    }
  }

  return (
    <AlertDialog open onOpenChange={(o) => !o && !pending && onClose()}>
      <AlertDialogContent onOpenAutoFocus={focusSelf}>
        <AlertDialogHeader>
          <AlertDialogTitle>{t.deleteTitle(<PluginText text={nameOf(target)} />)}</AlertDialogTitle>
          <AlertDialogDescription>{t.deleteDescription}</AlertDialogDescription>
        </AlertDialogHeader>
        <Banner show={error !== null} layout="inline" tone="error">
          {error !== null && errorText(error, target.id)}
        </Banner>
        <AlertDialogFooter>
          <AlertDialogCancel disabled={pending}>{common.cancel}</AlertDialogCancel>
          <AlertDialogConfirm variant="destructive" pending={pending} onConfirm={() => void run()}>
            {common.delete}
          </AlertDialogConfirm>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

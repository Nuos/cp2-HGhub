import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { tr } from "../../shared/i18n";
import { useToast } from "../../shared/model/store";
import { Button } from "../../shared/ui/ios/controls";
import { IDownload } from "../../shared/ui/icons";

type Episode = { sourceId: string; video: number; episode: number; title: string };

export default function DownloadEpisode(props: Episode) {
  const [saving, setSaving] = useState(false);
  const toast = useToast();
  async function save() {
    setSaving(true);
    toast(tr("offline.started"), "info");
    try {
      await invoke("offline_save", { ...props });
      toast(tr("offline.complete", props.title, props.episode), "ok");
    } catch (reason) {
      if (reason === "cancelled") return;
      const message = reason === "busy" ? tr("offline.busy")
        : reason === "exists" ? tr("offline.exists")
        : reason === "unsupported" ? tr("offline.unsupported")
        : reason === "storage" ? tr("offline.storage")
        : reason === "changed" ? tr("offline.changed")
        : reason === "limit" ? tr("offline.limit") : tr("offline.failed");
      toast(message, "info");
    } finally {
      setSaving(false);
    }
  }
  return <Button className="min-h-11 w-full gap-2 mt-3" variant="secondary" disabled={saving} onClick={save}>
    <IDownload size={17} />{saving ? tr("offline.saving") : tr("offline.save", props.episode)}
  </Button>;
}

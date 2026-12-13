import { lazy, Suspense, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { tr } from "../../shared/i18n";
import { Button } from "../../shared/ui/ios/controls";
import { Loader } from "../../shared/ui/ios/effects";
import { ConfirmDialog, DialogHeader, Modal } from "../../shared/ui/ui";
import { IChevR, IDownload } from "../../shared/ui/icons";

const VideoSurface = lazy(() => import("../playback/VideoSurface"));
type Item = { id: string; title: string; source: string; episode: number; bytes: number; percent: number; direct: boolean };

function Library({ close, size }: { close: () => void; size: (bytes: number) => string }) {
  const [items, setItems] = useState<Item[]>();
  const [current, setCurrent] = useState<Item>();
  const [deleting, setDeleting] = useState<Item>();
  const [error, setError] = useState("");
  const [revision, refresh] = useState(0);
  useEffect(() => {
    let disposed = false;
    let timer: ReturnType<typeof setTimeout>;
    async function read() {
      try {
        const result = await invoke<Item[]>("offline_list");
        if (disposed) return;
        setItems(result);
        if (result.some(item => item.percent < 100)) timer = setTimeout(read, 750);
      } catch {
        if (!disposed) setError(tr("offline.storage"));
      }
    }
    void read();
    return () => { disposed = true; clearTimeout(timer); };
  }, [revision]);
  async function remove(item: Item) {
    try {
      await invoke("offline_remove", { id: item.id });
      if (item.id === current?.id) setCurrent(undefined);
      setError("");
      refresh(n => n + 1);
    } catch { setError(tr("offline.storage")); }
    setDeleting(undefined);
  }
  return <div className="flex flex-col min-h-0" style={{ maxHeight: "80vh" }}>
    <DialogHeader title={tr("offline.library")} onClose={close} />
    <div className="scroll-y min-h-0 p-4">
      {current && <div className="mb-3">
        <div className="w-full overflow-hidden rounded-(--r-md) bg-black" style={{ height: "min(36vh, 300px)" }}>
          <Suspense fallback={<Loader />}>
            <VideoSurface key={current.id} nativeControls
              src={`hg-inline://offline/${current.id}/${current.direct ? "video.mp4" : "index.m3u8"}`}
              onError={() => setError(tr("offline.playError"))} />
          </Suspense>
        </div>
        <div className="mt-2 text-sm font-medium break-words">{tr("offline.episode", current.title, current.episode)}</div>
      </div>}
      {error && <div role="alert">{error} <Button onClick={() => {setError(""); refresh(n => n + 1);}}>{tr("common.retry")}</Button></div>}
      {!items && !error && <Loader />}
      {items && <div className="text-xs text-mut mb-3">{items.length ? tr("offline.total", size(items.reduce((n,x) => n + x.bytes, 0))) : tr("offline.empty")}</div>}
      {items?.map(item => <div key={item.id} className="py-3 border-t border-line">
        <div className="font-medium text-sm break-words">{tr("offline.episode", item.title, item.episode)}</div>
        <div className="text-xs text-mut mt-1 break-words">{item.source} · {size(item.bytes)}</div>
        <div className="flex items-center gap-2 mt-2">
          {item.percent < 100 ? <>
            <div role="progressbar" aria-label={item.title} aria-valuenow={item.percent} className="flex-1 rounded-full h-1 bg-s3">
              <div className="rounded-full h-full bg-primary" style={{width: `${item.percent}%`}} />
            </div>
            <span className="text-xs tabular-nums">{item.percent}%</span>
            <Button className="min-h-11 px-3" onClick={() => void remove(item)}>{tr("common.cancel")}</Button>
          </> : <>
            <Button variant="secondary" className="min-h-11 px-4" onClick={e => {
              setError(""); setCurrent(item);
              e.currentTarget.closest(".scroll-y")?.scrollTo(0, 0);
            }}>{tr("common.play")}</Button>
            <Button variant="danger" className="min-h-11 px-4 ml-auto" onClick={() => setDeleting(item)}>{tr("common.delete")}</Button>
          </>}
        </div>
      </div>)}
    </div>
    <ConfirmDialog open={!!deleting} title={tr("offline.delete")} body={deleting ? tr("offline.episode", deleting.title, deleting.episode) : ""}
      confirmLabel={tr("common.delete")} danger onClose={() => setDeleting(undefined)} onConfirm={() => deleting && remove(deleting)} />
  </div>;
}

export default function OfflineLibrary({ size }: { size: (bytes: number) => string }) {
  const [open, setOpen] = useState(false);
  return <>
    <Button className="ios-settings-row text-left pressable" onClick={() => setOpen(true)}>
      <span className="ios-setting-icon"><IDownload size={16} /></span>
      <span className="flex-1 min-w-0 text-[14px] text-on">{tr("offline.library")}</span><IChevR size={16} />
    </Button>
    <Modal label={tr("offline.library")} open={open} onClose={() => setOpen(false)} width={580}>
      {open && <Library close={() => setOpen(false)} size={size} />}
    </Modal>
  </>;
}

import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import clsx from "clsx";
import { Camera, CheckCircle2, CircleAlert, Copy, FileUp, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { uploadReceipts, type S } from "../api/client";
import { Button, ErrorNote } from "./ui";

export function UploadDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const navigate = useNavigate();
  const dialog = useRef<HTMLDialogElement>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const cameraInput = useRef<HTMLInputElement>(null);
  const [dragging, setDragging] = useState(false);
  const [results, setResults] = useState<S["UploadResult"][] | null>(null);

  const upload = useMutation({
    mutationFn: uploadReceipts,
    onSuccess: (r) => {
      setResults(r);
      qc.invalidateQueries({ queryKey: ["receipts"] });
      qc.invalidateQueries({ queryKey: ["stats"] });
    },
  });

  useEffect(() => {
    const d = dialog.current;
    if (!d) return;
    if (open && !d.open) {
      setResults(null);
      upload.reset();
      d.showModal();
    }
    if (!open && d.open) d.close();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  const send = (files: FileList | File[] | null) => {
    const list = Array.from(files ?? []);
    if (list.length) upload.mutate(list);
  };

  return (
    <dialog
      ref={dialog}
      onClose={onClose}
      className="m-auto w-[min(32rem,calc(100vw-2rem))] rounded-2xl border border-line bg-surface-1 p-0 text-ink backdrop:bg-black/50"
    >
      <div className="flex items-center justify-between border-b border-line px-5 py-4">
        <h2 className="text-lg font-semibold">{t("upload.title")}</h2>
        <button onClick={onClose} className="rounded-lg p-1.5 text-ink-2 hover:bg-surface-0" aria-label={t("common.close")}>
          <X className="size-5" />
        </button>
      </div>

      <div className="space-y-4 p-5">
        <div
          onDragOver={(e) => {
            e.preventDefault();
            setDragging(true);
          }}
          onDragLeave={() => setDragging(false)}
          onDrop={(e) => {
            e.preventDefault();
            setDragging(false);
            send(e.dataTransfer.files);
          }}
          className={clsx(
            "flex flex-col items-center gap-3 rounded-xl border-2 border-dashed px-4 py-8 text-center transition-colors",
            dragging ? "border-accent bg-surface-0" : "border-line",
          )}
        >
          <FileUp className="size-8 text-ink-3" aria-hidden />
          <p className="text-sm text-ink-2">{t("upload.drop")}</p>
          <div className="flex flex-wrap justify-center gap-2">
            <Button variant="primary" onClick={() => cameraInput.current?.click()} loading={upload.isPending}>
              <Camera className="size-4" aria-hidden />
              {t("upload.camera")}
            </Button>
            <Button onClick={() => fileInput.current?.click()} disabled={upload.isPending}>
              {t("upload.choose")}
            </Button>
          </div>
          <p className="text-xs text-ink-3">{t("upload.formats")}</p>
        </div>
        <input
          ref={fileInput}
          type="file"
          multiple
          accept="application/pdf,image/*"
          className="hidden"
          onChange={(e) => {
            send(e.target.files);
            e.target.value = "";
          }}
        />
        <input
          ref={cameraInput}
          type="file"
          accept="image/*"
          capture="environment"
          className="hidden"
          onChange={(e) => {
            send(e.target.files);
            e.target.value = "";
          }}
        />

        <ErrorNote error={upload.error} />

        {results && (
          <ul className="space-y-2">
            {results.map((r, i) => (
              <li key={i} className="flex items-center gap-2 text-sm">
                {r.error ? (
                  <CircleAlert className="size-4 shrink-0 text-bad" aria-hidden />
                ) : r.duplicate ? (
                  <Copy className="size-4 shrink-0 text-ink-3" aria-hidden />
                ) : (
                  <CheckCircle2 className="size-4 shrink-0 text-good" aria-hidden />
                )}
                <span className="min-w-0 flex-1 truncate">{r.filename ?? t("upload.file")}</span>
                <span className="text-ink-3">
                  {r.error ? t(`errors.${r.error}`, { defaultValue: r.error }) : r.duplicate ? t("upload.duplicate") : t("upload.queued")}
                </span>
              </li>
            ))}
          </ul>
        )}
        {results && (
          <div className="flex justify-end gap-2">
            <Button
              variant="primary"
              onClick={() => {
                onClose();
                const single = results.length === 1 ? results[0].receipt_id : null;
                if (single) navigate({ to: "/receipts/$id", params: { id: single } });
                else navigate({ to: "/receipts" });
              }}
            >
              {t("upload.view")}
            </Button>
          </div>
        )}
        <p className="text-xs text-ink-3">{t("upload.note")}</p>
      </div>
    </dialog>
  );
}

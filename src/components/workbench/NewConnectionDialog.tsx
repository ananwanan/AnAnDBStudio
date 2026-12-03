import { useEffect, useRef, useState, type FormEvent } from "react";
import { FolderOpen, LoaderCircle, X } from "lucide-react";
import { RemoteConnectionForm } from "@/components/connection-manager/RemoteConnectionForm";
import { useSqliteText } from "@/i18n/sqlite";
import { Button } from "@/components/ui/button";
import { chooseSqliteFile } from "@/services/sqlite-file-picker";
import { addSqliteConnection } from "@/stores/sqlite-workspace";

interface NewConnectionDialogProps {
  onClose: () => void;
}

export function NewConnectionDialog({ onClose }: NewConnectionDialogProps) {
  const { connection: text } = useSqliteText();
  const [remote, setRemote] = useState(false);
  const [path, setPath] = useState("");
  const [readOnly, setReadOnly] = useState(true);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!remote) inputRef.current?.focus();
  }, [remote]);

  useEffect(() => {
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape" && !pending) onClose();
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose, pending]);

  async function browse() {
    setError(null);
    try {
      const selected = await chooseSqliteFile();
      if (selected !== null) setPath(selected);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : text.pickerError);
    }
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!path.trim() || pending) return;
    setPending(true);
    setError(null);
    try {
      await addSqliteConnection(path.trim(), readOnly);
      onClose();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : text.connectionError);
    } finally {
      setPending(false);
    }
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
      <section
        role="dialog"
        aria-modal="true"
        aria-labelledby="sqlite-connect-title"
        className="max-h-[calc(100dvh-2rem)] w-full max-w-xl overflow-y-auto rounded-lg border bg-card p-5 text-card-foreground shadow-xl"
      >
        <div className="mb-4 flex items-center justify-between">
          <h2 id="sqlite-connect-title" className="text-base font-semibold">{remote ? text.remoteTitle : text.sqliteTitle}</h2>
          <Button variant="ghost" size="icon" aria-label={text.closeDialog} disabled={pending} onClick={onClose}>
            <X className="size-4" />
          </Button>
        </div>
        <div className="mb-4 flex gap-2" aria-label={text.connectionType}>
          <Button type="button" variant={remote ? "ghost" : "outline"} size="sm" disabled={pending} aria-pressed={!remote} onClick={() => setRemote(false)}>SQLite</Button>
          <Button type="button" variant={remote ? "outline" : "ghost"} size="sm" disabled={pending} aria-pressed={remote} onClick={() => setRemote(true)}>{text.remote}</Button>
        </div>
        {remote ? <RemoteConnectionForm pending={pending} onPending={setPending} onClose={onClose} /> :
        <form onSubmit={(event) => void submit(event)}>
          <label htmlFor="sqlite-database-path" className="mb-2 block text-sm font-medium">{text.file}</label>
          <div className="flex gap-2">
            <input
              ref={inputRef}
              id="sqlite-database-path"
              className="min-w-0 flex-1 rounded-md border bg-background px-3 py-2 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
              type="text"
              value={path}
              disabled={pending}
              placeholder={text.placeholder}
              onChange={(event) => setPath(event.target.value)}
              required
            />
            <Button type="button" variant="outline" disabled={pending} onClick={() => void browse()}>
              <FolderOpen className="size-4" /> {text.browse}
            </Button>
          </div>
          <label className="mt-4 flex cursor-pointer items-center gap-2 text-sm">
            <input type="checkbox" checked={readOnly} disabled={pending} onChange={(event) => setReadOnly(event.target.checked)} />
            {text.readOnly}
          </label>
          <p className="mt-2 text-xs text-muted-foreground">
            {text.existingOnly}
          </p>
          {error && <p role="alert" className="mt-3 text-sm text-destructive">{error}</p>}
          <div className="mt-5 flex justify-end gap-2">
            <Button type="button" variant="outline" disabled={pending} onClick={onClose}>{text.cancel}</Button>
            <Button type="submit" disabled={pending || !path.trim()}>
              {pending && <LoaderCircle className="size-4 animate-spin" />}
              {text.connect}
            </Button>
          </div>
        </form>}
      </section>
    </div>
  );
}

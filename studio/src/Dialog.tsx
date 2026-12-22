import { useEffect, useRef, type ReactNode } from "react";

export function Dialog({ title, children, close }: { title: string; children: ReactNode; close: () => void }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => { ref.current?.showModal(); }, []);
  return <dialog ref={ref} aria-label={title} onCancel={event=>{event.preventDefault();close();}}>
    <div className="line"><h2>{title}</h2><button aria-label="Close" onClick={close}>×</button></div>
    {children}
  </dialog>;
}

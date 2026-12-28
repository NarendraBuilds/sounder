/** Renders the pending confirm/prompt dialog from `store/dialogs`. */
import { useEffect, useState } from "react";
import { useDialogs } from "../store/dialogs";
import { TextField } from "./controls";
import { Modal } from "./overlay";

/** Renders the confirm/prompt dialog requested through `store/dialogs`. */
export function DialogHost() {
  const req = useDialogs((s) => s.request);
  const settle = useDialogs((s) => s.settle);
  const [text, setText] = useState("");
  useEffect(() => setText(req?.input?.value ?? ""), [req]);
  if (!req) return null;
  const submit = () => settle(req.input ? text : true);
  return (
    <Modal
      title={req.title}
      onClose={() => settle(null)}
      footer={
        <>
          <button type="button" className="btn" onClick={() => settle(null)}>
            Cancel
          </button>
          <button
            type="button"
            className={`btn ${req.danger ? "btn-danger" : "btn-primary"}`}
            disabled={req.input ? !text.trim() : false}
            data-autofocus={req.input ? undefined : ""}
            onClick={submit}
          >
            {req.confirmLabel}
          </button>
        </>
      }
    >
      {req.message && <p>{req.message}</p>}
      {req.input && (
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (text.trim()) submit();
          }}
        >
          <TextField label={req.input.label} value={text} placeholder={req.input.placeholder} onChange={setText} autoFocus />
        </form>
      )}
    </Modal>
  );
}

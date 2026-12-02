import { useReminderStore } from '../state/useReminderStore';

export function ToastHost() {
  const toasts = useReminderStore((s) => s.toasts);
  const dismissToast = useReminderStore((s) => s.dismissToast);

  if (toasts.length === 0) return null;

  return (
    <div className="toast-stack" aria-live="polite">
      {toasts.map((t) => (
        <div key={t.id} className={`toast-item ${t.tone}`} role="status">
          <span>{t.text}</span>
          <button
            type="button"
            className="btn btn-ghost btn-xs"
            onClick={() => dismissToast(t.id)}
          >
            关闭
          </button>
        </div>
      ))}
    </div>
  );
}

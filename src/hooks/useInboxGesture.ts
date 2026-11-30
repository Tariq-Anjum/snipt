import { useEffect, useRef, useState } from 'react';
import type { PointerEvent } from 'react';
import type { SwipeAction } from '../api/messagingPreferences';

export function useInboxGesture(menu: () => void, action: (action: SwipeAction) => void, leftToRight: SwipeAction, rightToLeft: SwipeAction) {
  const pointer = useRef<{ id: number; x: number; y: number; vertical: boolean } | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const suppressClick = useRef(false);
  const [offset, setOffset] = useState(0);
  const clearTimer = () => clearTimeout(timer.current);
  useEffect(() => () => clearTimeout(timer.current), []);

  function end() {
    clearTimer();
    pointer.current = null;
    setOffset(0);
  }

  return {
    offset,
    suppressClick,
    handlers: {
      onPointerDown(e: PointerEvent<HTMLButtonElement>) {
        if (e.button !== 0 || !e.isPrimary) return;
        suppressClick.current = false;
        pointer.current = { id: e.pointerId, x: e.clientX, y: e.clientY, vertical: false };
        timer.current = setTimeout(() => {
          suppressClick.current = true;
          end();
          menu();
        }, 500);
      },
      onPointerMove(e: PointerEvent<HTMLButtonElement>) {
        const p = pointer.current;
        if (!p || p.id !== e.pointerId) return;
        const dx = e.clientX - p.x;
        const dy = e.clientY - p.y;
        if (Math.max(Math.abs(dx), Math.abs(dy)) > 8) clearTimer();
        if (Math.abs(dy) > 10 && Math.abs(dy) > Math.abs(dx)) p.vertical = true;
        if (p.vertical || Math.abs(dx) <= 10) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        suppressClick.current = true;
        if ((dx > 0 ? leftToRight : rightToLeft) !== 'none') setOffset(Math.max(-96, Math.min(96, dx)));
      },
      onPointerUp(e: PointerEvent<HTMLButtonElement>) {
        const p = pointer.current;
        const dx = p ? e.clientX - p.x : 0;
        end();
        if (p && !p.vertical && Math.abs(dx) >= 65) {
          suppressClick.current = true;
          action(dx > 0 ? leftToRight : rightToLeft);
        }
      },
      onPointerLeave(e: PointerEvent<HTMLButtonElement>) {
        if (!e.currentTarget.hasPointerCapture(e.pointerId)) end();
      },
      onPointerCancel: end,
      onContextMenu(e: React.MouseEvent<HTMLButtonElement>) {
        e.preventDefault();
        suppressClick.current = true;
        end();
        menu();
      },
    },
  };
}

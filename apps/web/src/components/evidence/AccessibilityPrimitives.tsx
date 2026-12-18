// Phase 8: Accessibility Primitives
// Reusable a11y components for all evidence UI

'use client';

import React, { useId, useRef, useEffect, useCallback } from 'react';

// ============================================================================
// FOCUS MANAGEMENT
// ============================================================================

/**
 * Focus trap for modals, drawers, and panels
 */
export function FocusTrap({
  children,
  active = true,
  onEscape,
  className,
  ...rest
}: {
  children: React.ReactNode;
  active?: boolean;
  onEscape?: () => void;
  className?: string;
} & Omit<React.HTMLAttributes<HTMLDivElement>, 'className'>) {
  const containerRef = useRef<HTMLDivElement>(null);
  const previousActiveElement = useRef<HTMLElement | null>(null);
  // Latest Escape callback without re-running the trap effect (and stealing /
  // restoring focus) on every parent re-render (e.g. SSE-driven pages).
  const escapeRef = useRef(onEscape);
  useEffect(() => {
    escapeRef.current = onEscape;
  });

  useEffect(() => {
    if (!active) return;

    const container = containerRef.current;
    if (!container) return;
    const dialogEl = container;

    previousActiveElement.current = document.activeElement as HTMLElement;

    const getFocusable = () =>
      Array.from(
        container.querySelectorAll<HTMLElement>(
          'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'
        )
      ).filter((el) => {
        // offsetParent is unreliable for fixed-position subtrees; use computed style.
        const style = window.getComputedStyle(el);
        return style.display !== 'none' && style.visibility !== 'hidden';
      });

    getFocusable()[0]?.focus();

    function handleTab(e: KeyboardEvent) {
      if (e.key !== 'Tab') return;
      // Recompute per press: modal content can change after mount (async lists).
      const focusable = getFocusable();
      if (focusable.length === 0) return;
      const first = focusable[0];
      const last = focusable[focusable.length - 1];

      if (e.shiftKey) {
        if (document.activeElement === first || !dialogEl.contains(document.activeElement)) {
          e.preventDefault();
          last.focus();
        }
      } else if (document.activeElement === last || !dialogEl.contains(document.activeElement)) {
        e.preventDefault();
        first.focus();
      }
    }

    function handleEscape(e: KeyboardEvent) {
      if (e.key === 'Escape') {
        escapeRef.current?.();
      }
    }

    container.addEventListener('keydown', handleTab);
    container.addEventListener('keydown', handleEscape);

    return () => {
      container.removeEventListener('keydown', handleTab);
      container.removeEventListener('keydown', handleEscape);
      previousActiveElement.current?.focus();
    };
  }, [active]);

  return (
    <div ref={containerRef} tabIndex={-1} className={className} {...rest}>
      {children}
    </div>
  );
}

/**
 * Auto-focus on mount
 */
export function useAutoFocus<T extends HTMLElement>() {
  const ref = useRef<T>(null);
  useEffect(() => {
    ref.current?.focus();
  }, []);
  return ref;
}

/**
 * Restore focus to trigger element after modal closes
 */
export function useReturnFocus() {
  const triggerRef = useRef<HTMLElement>(null);

  const setTrigger = useCallback((el: HTMLElement | null) => {
    triggerRef.current = el;
  }, []);

  const returnFocus = useCallback(() => {
    triggerRef.current?.focus();
  }, []);

  return { setTrigger, returnFocus };
}

// ============================================================================
// ARIA HELPERS
// ============================================================================

/**
 * Generate unique IDs for aria relationships
 */
export function useAriaIds(base: string) {
  const id = useId();
  return {
    id: `${base}-${id}`,
    labelledby: `${base}-${id}-label`,
    describedby: `${base}-${id}-desc`,
    controls: `${base}-${id}-controls`,
    owns: `${base}-${id}-owns`,
  };
}

/**
 * Live region for announcements
 */
export function LiveRegion({ message, politeness = 'polite' }: { message: string; politeness?: 'polite' | 'assertive' }) {
  const id = useId();
  return (
    <div
      id={id}
      role="status"
      aria-live={politeness}
      aria-atomic="true"
      className="sr-only"
      style={{
        position: 'absolute',
        width: 1,
        height: 1,
        padding: 0,
        margin: -1,
        overflow: 'hidden',
        clip: 'rect(0, 0, 0, 0)',
        whiteSpace: 'nowrap',
        border: 0,
      }}
    >
      {message}
    </div>
  );
}

/**
 * Visually hidden but screen-reader accessible
 */
export function VisuallyHidden({ children }: { children: React.ReactNode }) {
  return (
    <span
      style={{
        position: 'absolute',
        width: 1,
        height: 1,
        padding: 0,
        margin: -1,
        overflow: 'hidden',
        clip: 'rect(0, 0, 0, 0)',
        whiteSpace: 'nowrap',
        border: 0,
      }}
      aria-hidden="false"
    >
      {children}
    </span>
  );
}

// ============================================================================
// KEYBOARD NAVIGATION
// ============================================================================

/**
 * Arrow key navigation for lists, grids, trees
 */
export function useArrowNavigation<T extends HTMLElement>({
  items,
  onSelect,
  orientation = 'vertical',
  loop = true,
}: {
  items: T[];
  onSelect?: (item: T, index: number) => void;
  orientation?: 'vertical' | 'horizontal' | 'both';
  loop?: boolean;
}) {
  const focusedIndex = React.useRef(-1);
  const listRef = useRef<HTMLDivElement>(null);

  const handleKeyDown = (e: React.KeyboardEvent) => {
    const vertical = orientation === 'vertical' || orientation === 'both';
    const horizontal = orientation === 'horizontal' || orientation === 'both';

    let newIndex = focusedIndex.current;

    if (vertical && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
      e.preventDefault();
      const delta = e.key === 'ArrowDown' ? 1 : -1;
      newIndex = (focusedIndex.current + delta + items.length) % items.length;
      if (!loop && (newIndex < 0 || newIndex >= items.length)) {
        newIndex = Math.max(0, Math.min(items.length - 1, newIndex));
      }
    } else if (horizontal && (e.key === 'ArrowRight' || e.key === 'ArrowLeft')) {
      e.preventDefault();
      const delta = e.key === 'ArrowRight' ? 1 : -1;
      newIndex = (focusedIndex.current + delta + items.length) % items.length;
      if (!loop && (newIndex < 0 || newIndex >= items.length)) {
        newIndex = Math.max(0, Math.min(items.length - 1, newIndex));
      }
    } else if (e.key === 'Home') {
      e.preventDefault();
      newIndex = 0;
    } else if (e.key === 'End') {
      e.preventDefault();
      newIndex = items.length - 1;
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      if (focusedIndex.current >= 0 && onSelect) {
        onSelect(items[focusedIndex.current], focusedIndex.current);
      }
      return;
    } else {
      return;
    }

    focusedIndex.current = newIndex;
    items[newIndex]?.focus();
  };

  return { listRef, onKeyDown: handleKeyDown };
}

// ============================================================================
// REDUCED MOTION
// ============================================================================

/**
 * Detect and respect prefers-reduced-motion
 */
export function useReducedMotion(): boolean {
  const [reduced, setReduced] = React.useState<boolean>(() =>
    typeof window !== 'undefined'
      ? window.matchMedia('(prefers-reduced-motion: reduce)').matches
      : false
  );

  React.useEffect(() => {
    const mediaQuery = window.matchMedia('(prefers-reduced-motion: reduce)');
    const handler = (e: MediaQueryListEvent) => setReduced(e.matches);
    mediaQuery.addEventListener('change', handler);
    return () => mediaQuery.removeEventListener('change', handler);
  }, []);

  return reduced;
}

/**
 * Conditional animation based on reduced motion preference
 */
export function useAnimationDuration(normal: number, reduced: number = 0): number {
  const prefersReduced = useReducedMotion();
  return prefersReduced ? reduced : normal;
}

// ============================================================================
// CONTRAST & COLOR
// ============================================================================

/**
 * Ensure color is never the only signal - add pattern/icon/text
 */
export function StatusIndicator({
  status,
  label,
  icon,
  pattern,
}: {
  status: 'success' | 'warning' | 'error' | 'info' | 'loading';
  label: string;
  icon?: React.ReactNode;
  pattern?: 'solid' | 'dashed' | 'dotted';
}) {
  const patterns = {
    success: '✓',
    warning: '⚠',
    error: '✕',
    info: 'ℹ',
    loading: '⟳',
  };

  return (
    <span
      className={`status-indicator status-${status}`}
      style={{
        display: 'inline-flex',
        alignItems: 'center',
        gap: 6,
        padding: '4px 10px',
        borderRadius: 9999,
        fontSize: '13px',
        fontWeight: 500,
        border: `2px ${pattern ?? 'solid'}`,
        // Color + text + icon = never color-only
      }}
      role="status"
      aria-label={label}
    >
      {icon ?? <span aria-hidden="true">{patterns[status]}</span>}
      <span>{label}</span>
    </span>
  );
}

// ============================================================================
// PROGRESS & CANCELLATION
// ============================================================================

interface AccessibleProgressProps {
  value: number;
  max?: number;
  label: string;
  description?: string;
  showPercentage?: boolean;
}

export function AccessibleProgress({
  value,
  max = 100,
  label,
  description,
  showPercentage = true,
}: AccessibleProgressProps) {
  const percentage = Math.round((value / max) * 100);
  const id = useId();

  return (
    <div className="accessible-progress" role="progressbar" aria-valuenow={value} aria-valuemin={0} aria-valuemax={max} aria-label={label} aria-describedby={description ? `${id}-desc` : undefined}>
      <div className="progress-label" style={{ display: 'flex', justifyContent: 'space-between', marginBottom: 4 }}>
        <span>{label}</span>
        {showPercentage && <span>{percentage}%</span>}
      </div>
      <div className="progress-bar" style={{ height: 8, backgroundColor: '#e5e7eb', borderRadius: 4, overflow: 'hidden' }}>
        <div
          className="progress-fill"
          style={{
            width: `${percentage}%`,
            height: '100%',
            backgroundColor: '#16a34a',
            transition: 'width 0.3s ease',
          }}
        />
      </div>
      {description && <p id={`${id}-desc`} className="progress-description" style={{ marginTop: 4, fontSize: '12px', color: '#6b7280' }}>{description}</p>}
    </div>
  );
}

// ============================================================================
// PAGINATION & BOUNDED RENDERING
// ============================================================================

interface PaginationProps<T> {
  items: T[];
  pageSize: number;
  currentPage: number;
  onPageChange: (page: number) => void;
  renderItem: (item: T, index: number) => React.ReactNode;
  renderItemKey: (item: T, index: number) => string;
  ariaLabel?: string;
}

export function Pagination<T>({
  items,
  pageSize,
  currentPage,
  onPageChange,
  renderItem,
  renderItemKey,
  ariaLabel = 'Paginated list',
}: PaginationProps<T>) {
  const totalPages = Math.ceil(items.length / pageSize);
  const start = currentPage * pageSize;
  const end = Math.min(start + pageSize, items.length);
  const pageItems = items.slice(start, end);

  return (
    <div className="pagination-container" role="region" aria-label={ariaLabel}>
      <div className="pagination-items" role="list">
        {pageItems.map((item, i) => (
          <div key={renderItemKey(item, i)} role="listitem">
            {renderItem(item, start + i)}
          </div>
        ))}
      </div>

      {totalPages > 1 && (
        <nav className="pagination-controls" aria-label="Pagination">
          <button
            onClick={() => onPageChange(currentPage - 1)}
            disabled={currentPage === 0}
            aria-label="Previous page"
            style={{ marginRight: 8 }}
          >
            Previous
          </button>
          <span aria-live="polite">
            Page {currentPage + 1} of {totalPages}
          </span>
          <button
            onClick={() => onPageChange(currentPage + 1)}
            disabled={currentPage === totalPages - 1}
            aria-label="Next page"
            style={{ marginLeft: 8 }}
          >
            Next
          </button>
        </nav>
      )}

      <p className="pagination-info" style={{ fontSize: '13px', color: '#6b7280' }}>
        Showing {start + 1}–{end} of {items.length} items
      </p>
    </div>
  );
}
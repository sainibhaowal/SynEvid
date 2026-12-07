// Phase 8: Recovery Actions Component
// Every error/failure shows named operation and recovery action

'use client';

import React from 'react';
import type { RecoveryAction } from '../../viewmodels/types';

interface RecoveryActionsProps {
  actions: RecoveryAction[];
  onAction?: (action: RecoveryAction) => void;
  layout?: 'inline' | 'stack' | 'dropdown';
  className?: string;
}

export function RecoveryActions({
  actions,
  onAction,
  layout = 'stack',
  className = '',
}: RecoveryActionsProps) {
  if (actions.length === 0) return null;

  const primaryActions = actions.filter(a => a.primary);
  const secondaryActions = actions.filter(a => !a.primary);

  const handleAction = (action: RecoveryAction) => {
    onAction?.(action);
    action.action?.();
  };

  return (
    <div
      className={`recovery-actions ${className}`}
      role="region"
      aria-label="Recovery actions"
      data-testid="recovery-actions"
    >
      {layout === 'inline' && (
        <div className="actions-inline" style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
          {primaryActions.map((action, i) => (
            <RecoveryButton key={i} action={action} onClick={handleAction} variant="primary" />
          ))}
          {secondaryActions.map((action, i) => (
            <RecoveryButton key={i} action={action} onClick={handleAction} variant="secondary" />
          ))}
        </div>
      )}

      {layout === 'stack' && (
        <div className="actions-stack" style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
          {primaryActions.map((action, i) => (
            <RecoveryButton key={i} action={action} onClick={handleAction} variant="primary" fullWidth />
          ))}
          {secondaryActions.map((action, i) => (
            <RecoveryButton key={i} action={action} onClick={handleAction} variant="secondary" fullWidth />
          ))}
        </div>
      )}

      {layout === 'dropdown' && (
        <div className="actions-dropdown" style={{ position: 'relative', display: 'inline-block' }}>
          <button
            className="dropdown-trigger"
            aria-haspopup="true"
            aria-expanded="false"
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: 8,
              padding: '8px 12px',
              backgroundColor: '#f3f4f6',
              border: '1px solid #d1d5db',
              borderRadius: 6,
              cursor: 'pointer',
            }}
          >
            <span>Actions</span>
            <span aria-hidden="true">▼</span>
          </button>
          <div
            className="dropdown-menu"
            role="menu"
            style={{
              position: 'absolute',
              top: '100%',
              right: 0,
              marginTop: 4,
              minWidth: 200,
              backgroundColor: 'white',
              border: '1px solid #d1d5db',
              borderRadius: 6,
              boxShadow: '0 4px 6px -1px rgba(0,0,0,0.1)',
              zIndex: 50,
              overflow: 'hidden',
            }}
          >
            {primaryActions.map((action, i) => (
              <button
                key={i}
                role="menuitem"
                onClick={() => handleAction(action)}
                style={{
                  width: '100%',
                  padding: '8px 12px',
                  textAlign: 'left',
                  backgroundColor: 'transparent',
                  border: 'none',
                  cursor: 'pointer',
                  fontWeight: 600,
                  color: '#166534',
                }}
              >
                {action.label}
              </button>
            ))}
            {secondaryActions.length > 0 && (
              <>
                <hr style={{ margin: '4px 0', border: 'none', borderTop: '1px solid #e5e7eb' }} />
                {secondaryActions.map((action, i) => (
                  <button
                    key={i}
                    role="menuitem"
                    onClick={() => handleAction(action)}
                    style={{
                      width: '100%',
                      padding: '8px 12px',
                      textAlign: 'left',
                      backgroundColor: 'transparent',
                      border: 'none',
                      cursor: 'pointer',
                      color: '#374151',
                    }}
                  >
                    {action.label}
                  </button>
                ))}
              </>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

interface RecoveryButtonProps {
  action: RecoveryAction;
  onClick: (action: RecoveryAction) => void;
  variant?: 'primary' | 'secondary';
  fullWidth?: boolean;
}

function RecoveryButton({ action, onClick, variant = 'primary', fullWidth = false }: RecoveryButtonProps) {
  const isPrimary = variant === 'primary';

  return (
    <button
      type="button"
      onClick={() => onClick(action)}
      style={{
        display: 'inline-flex',
        alignItems: 'center',
        justifyContent: fullWidth ? 'flex-start' : 'center',
        gap: 8,
        padding: '8px 16px',
        borderRadius: 6,
        cursor: 'pointer',
        fontWeight: isPrimary ? 600 : 500,
        fontSize: '14px',
        width: fullWidth ? '100%' : 'auto',
        backgroundColor: isPrimary ? '#166534' : '#f3f4f6',
        color: isPrimary ? 'white' : '#374151',
        border: isPrimary ? 'none' : '1px solid #d1d5db',
        transition: 'background-color 0.15s ease',
      }}
      onMouseEnter={(e) => {
        e.currentTarget.style.backgroundColor = isPrimary ? '#15803d' : '#e5e7eb';
      }}
      onMouseLeave={(e) => {
        e.currentTarget.style.backgroundColor = isPrimary ? '#166534' : '#f3f4f6';
      }}
      aria-label={`${action.label}: ${action.description}`}
    >
      <span>{action.label}</span>
      {action.description && (
        <span style={{ fontSize: '12px', opacity: 0.8, fontWeight: 400 }}>
          — {action.description}
        </span>
      )}
    </button>
  );
}

// Inline recovery banner for error states
interface RecoveryBannerProps {
  error: { message: string; code: string };
  recovery: RecoveryAction[];
  onAction?: (action: RecoveryAction) => void;
  onDismiss?: () => void;
}

export function RecoveryBanner({ error, recovery, onAction, onDismiss }: RecoveryBannerProps) {
  return (
    <div
      className="recovery-banner"
      role="alert"
      style={{
        display: 'flex',
        flexDirection: 'column',
        gap: 12,
        padding: 16,
        backgroundColor: '#fef2f2',
        border: '1px solid #fecaca',
        borderRadius: 8,
        borderLeft: '4px solid #ef4444',
      }}
    >
      <div style={{ display: 'flex', alignItems: 'flex-start', gap: 12 }}>
        <div style={{ flex: 1 }}>
          <div style={{ fontWeight: 600, color: '#991b1b', marginBottom: 4 }}>
            {error.message}
          </div>
          <div style={{ fontSize: '13px', color: '#7f1d1d', fontFamily: 'monospace' }}>
            Code: {error.code}
          </div>
        </div>
        {onDismiss && (
          <button
            onClick={onDismiss}
            aria-label="Dismiss error"
            style={{
              padding: 4,
              backgroundColor: 'transparent',
              border: 'none',
              cursor: 'pointer',
              color: '#991b1b',
              fontSize: 18,
              lineHeight: 1,
            }}
          >
            ✕
          </button>
        )}
      </div>

      {recovery.length > 0 && (
        <RecoveryActions actions={recovery} onAction={onAction} layout="stack" />
      )}
    </div>
  );
}
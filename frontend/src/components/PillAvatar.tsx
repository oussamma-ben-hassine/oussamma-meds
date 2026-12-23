import React from 'react';
import { resolveAssetUrl } from '../api';

interface Props {
  photoUrl: string;
  colorTag: string;
  name: string;
  size?: 'sm' | 'lg';
  onZoom?: (url: string, caption: string) => void;
}

export const PillAvatar: React.FC<Props> = ({
  photoUrl,
  colorTag,
  name,
  size = 'sm',
  onZoom,
}) => {
  const fullUrl = resolveAssetUrl(photoUrl);
  const cls = size === 'lg' ? 'med-photo-lg' : 'med-photo-sm';

  if (fullUrl) {
    return (
      <img
        src={fullUrl}
        alt={name}
        className={cls}
        onClick={() => onZoom?.(fullUrl, name)}
      />
    );
  }

  return (
    <div
      className={cls}
      style={{
        display: 'grid',
        placeItems: 'center',
        background: `linear-gradient(135deg, ${colorTag || '#2563eb'}22, ${colorTag || '#2563eb'}44)`,
        borderColor: colorTag || '#2563eb',
        cursor: 'default',
      }}
      aria-label={name}
    >
      <svg
        width={size === 'lg' ? 96 : 38}
        height={size === 'lg' ? 96 : 38}
        viewBox="0 0 64 64"
      >
        <g transform="translate(32 32) rotate(-35)">
          <rect
            x="-22"
            y="-11"
            width="44"
            height="22"
            rx="11"
            fill="#ffffff"
            stroke={colorTag || '#2563eb'}
            strokeWidth="3.5"
          />
          <path
            d="M 0 -11 H 11 A 11 11 0 0 1 11 11 H 0 Z"
            fill={colorTag || '#2563eb'}
          />
        </g>
      </svg>
    </div>
  );
};

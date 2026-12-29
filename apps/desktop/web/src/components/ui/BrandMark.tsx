import { useId } from "react";

export function BrandMark({ className = "w-8 h-8" }: { className?: string }) {
  const uid = useId();
  const bgId = `${uid}-bg`;
  const glowId = `${uid}-glow`;

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      viewBox="24 24 464 464"
      fill="none"
      aria-hidden="true"
      focusable="false"
      className={className}
    >
      <defs>
        <linearGradient
          id={bgId}
          x1="468"
          y1="36"
          x2="44"
          y2="476"
          gradientUnits="userSpaceOnUse"
        >
          <stop offset="0" stopColor="#14B8A6" />
          <stop offset="0.52" stopColor="#0E7C73" />
          <stop offset="1" stopColor="#084C47" />
        </linearGradient>
        <radialGradient id={glowId} cx="0.5" cy="0.5" r="0.5">
          <stop offset="0" stopColor="#F97316" stopOpacity="0.55" />
          <stop offset="1" stopColor="#F97316" stopOpacity="0" />
        </radialGradient>
      </defs>
      <rect x="24" y="24" width="464" height="464" rx="112" fill={`url(#${bgId})`} />
      <rect
        x="40"
        y="40"
        width="432"
        height="432"
        rx="98"
        stroke="#FFFFFF"
        strokeOpacity="0.18"
        strokeWidth="4"
      />
      <path
        d="M 248 132 A 136 136 0 1 0 384 268 H 272.04 L 344 196.04 V 232 H 378 V 138 H 284 V 172 H 319.96 L 248 243.96 V 302 H 344.17 A 102 102 0 1 1 248 166 Z"
        fill="#FFFFFF"
      />
      <circle cx="412" cy="104" r="40" fill={`url(#${glowId})`} />
      <circle cx="412" cy="104" r="18" fill="#F97316" />
    </svg>
  );
}

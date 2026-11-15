/**
 * The diff2demo mark: a diff's plus and minus becoming a play button, on a DataXight-green tile.
 * Same geometry as `public/favicon.svg` (which cannot read CSS variables, so it repeats the hex values).
 */
export function LogoMark({ size = 24 }: { size?: number }) {
  return (
    <svg className="logo-mark" width={size} height={size} viewBox="0 0 24 24" aria-hidden="true">
      <rect x="1" y="1" width="22" height="22" rx="4" fill="var(--brand)" />
      <path d="M5 8.5h5M7.5 6v5M5 15.5h5" stroke="var(--on-brand)" strokeWidth="2.5" strokeLinecap="square" fill="none" />
      <path d="M13 6.5v11l7-5.5z" fill="var(--on-brand)" />
    </svg>
  );
}

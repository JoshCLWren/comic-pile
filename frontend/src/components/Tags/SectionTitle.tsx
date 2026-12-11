/** Section heading shared by the tag editor panels. */
export function SectionTitle({ children }: { children: React.ReactNode }) {
  return (
    <h3 className="text-sm font-bold text-[var(--theme-text-primary)]">{children}</h3>
  )
}

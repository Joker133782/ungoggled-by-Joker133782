import type { ReactNode } from "react";

/**
 * Shared panel header: an icon badge, the title, an optional "experimental"
 * tag, optional trailing controls (e.g. a toggle), and a "?" link into the
 * in-app wiki for anyone who wants the long explanation.
 */
export function PanelHead({
  icon,
  title,
  experimental,
  wiki,
  children,
}: {
  icon: ReactNode;
  title: string;
  experimental?: boolean;
  wiki: string;
  children?: ReactNode;
}) {
  return (
    <div className="panel-head">
      <span className="icon-badge">{icon}</span>
      <h2>{title}</h2>
      {experimental && <span className="tag">EXPERIMENTAL</span>}
      {children}
      <HelpLink wiki={wiki} topic={title} />
    </div>
  );
}

/** One group of related actions inside a panel (the System panel's power,
 *  diagnostics, settings file, tour): a bordered tile with a small head. */
export function SysGroup({
  id,
  icon,
  title,
  wiki,
  children,
}: {
  id: string;
  icon: ReactNode;
  title: string;
  wiki: string;
  children: ReactNode;
}) {
  return (
    <div className="sys-group" role="group" aria-labelledby={id}>
      <div className="sys-group-head">
        <span className="icon-badge">{icon}</span>
        <h3 id={id}>{title}</h3>
        <HelpLink wiki={wiki} topic={title} inline />
      </div>
      {children}
    </div>
  );
}

/** The "?" into the help page; `inline` sits in a line instead of the
 *  panel's top-right corner. */
export function HelpLink({
  wiki,
  topic,
  inline,
}: {
  wiki: string;
  topic: string;
  inline?: boolean;
}) {
  return (
    <a
      className={inline ? "help-link inline" : "help-link"}
      href={`/wiki.html#${wiki}`}
      target="_blank"
      rel="noreferrer"
      aria-label={`Help: ${topic}`}
      title={`Help: ${topic}`}
    >
      ?
    </a>
  );
}

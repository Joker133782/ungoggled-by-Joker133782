import { listNote } from "../notes";
import { RELEASE_NOTES } from "../release-notes";
import { PANELS } from "../walkthrough";
import { ICONS } from "./Walkthrough";
import { IconSparkle } from "./icons";

/**
 * A release's `### In short` bullets as small cards: the short title as a
 * heading with the icon of the panel it is about (a spark when it names
 * none), the rest of the sentence muted underneath. The same look as the
 * walkthrough's cards. Older plain bullets show as one text.
 */
export function NoteList({ notes }: { notes: string[] }) {
  return (
    <ul className="note-list">
      {notes.map((bullet, i) => {
        const note = listNote(bullet, RELEASE_NOTES.bullets);
        const panel = note.hint ? PANELS[note.hint] : undefined;
        const Icon = panel ? ICONS[panel.icon] : IconSparkle;
        return (
          <li key={i} className="note-card">
            <span className="icon-badge" aria-hidden="true">
              <Icon />
            </span>
            <div>
              {note.title && <h4>{note.title}</h4>}
              {note.text && <p>{note.text}</p>}
            </div>
          </li>
        );
      })}
    </ul>
  );
}

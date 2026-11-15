import { useState } from 'react';
import { Search } from 'lucide-react';
import { Combobox, ComboboxContent, ComboboxEmpty, ComboboxInput, ComboboxItem, ComboboxItemText, ComboboxList } from '@ui-sdk/react/combobox';
import type { ProjectSummary } from '../../shared/api.ts';
import { projectHref } from '../router.ts';

/** Tabs that fit one row at 1180px; past this, the rest are one search away instead of scrolled off the edge. */
const MAX_TABS = 5;

/**
 * The project switcher. Up to MAX_TABS projects show as tabs: the open one plus the most recently worked on
 * (newest Demo first). With more projects, a search field after the tabs finds any of them by name or path.
 */
export function ProjectTabs({ projects, current }: { projects: ProjectSummary[]; current: ProjectSummary | undefined }) {
  const recent = [...projects].sort((a, b) => lastActivity(b).localeCompare(lastActivity(a)));
  const shown = recent.slice(0, MAX_TABS);
  if (current && !shown.includes(current)) shown[shown.length - 1] = current;
  // Tabs keep the list's own order so they do not jump around as Demos update.
  const tabs = projects.filter((p) => shown.includes(p));

  return (
    <nav className="project-tabs" aria-label="Projects">
      {tabs.map((p) => (
        <a key={p.id} href={projectHref(p.id)} aria-current={p.id === current?.id ? 'page' : undefined}>
          {p.name}
          <span className="count-chip">{p.demos.length}</span>
        </a>
      ))}
      {projects.length > MAX_TABS && <ProjectFinder projects={projects} count={projects.length} />}
    </nav>
  );
}

function ProjectFinder({ projects, count }: { projects: ProjectSummary[]; count: number }) {
  // The field is a way to jump, not a value to keep: it empties once a project is picked.
  const [query, setQuery] = useState('');
  return (
    <Combobox<string>
      value={null}
      query={query}
      // Only typing fills the field; picking, Escape or leaving empties it instead of writing the name back.
      onQueryChange={(q, details) => setQuery(details.reason === 'input-change' ? q : '')}
      autoHighlight
      onValueChange={(id) => { if (id) location.hash = projectHref(id); }}
      itemToLabel={(id) => projects.find((p) => p.id === id)?.name ?? id}
    >
      <label className="project-finder">
        <Search size={14} strokeWidth={1.75} aria-hidden="true" />
        <ComboboxInput className="project-finder-input" placeholder={`All ${count} projects`} aria-label="Find a project" />
      </label>
      <ComboboxContent className="menu project-finder-menu" side="bottom" align="end" sideOffset={4}>
        <ComboboxList>
          {projects.map((p) => (
            <ComboboxItem key={p.id} value={p.id} label={p.name} keywords={[p.path]} className="menu-item project-finder-item">
              <ComboboxItemText>{p.name}</ComboboxItemText>
              <span className="muted meta">{p.demos.length} {p.demos.length === 1 ? 'Demo' : 'Demos'}</span>
            </ComboboxItem>
          ))}
        </ComboboxList>
        <ComboboxEmpty className="menu-label">No project matches.</ComboboxEmpty>
      </ComboboxContent>
    </Combobox>
  );
}

/** When the project was last worked on: its newest Demo's update time, or never. ISO strings sort as times. */
function lastActivity(p: ProjectSummary): string {
  return p.demos.reduce((latest, d) => (d.updatedAt > latest ? d.updatedAt : latest), '');
}

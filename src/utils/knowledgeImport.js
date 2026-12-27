import { normalizeKnowledgeEntry } from './commandKnowledge.js';

function definition(entry) {
  return JSON.stringify([entry.title, entry.command, entry.trigger, entry.category, entry.tags,
    entry.description, entry.favorite, entry.safetyLevel, entry.executionPolicy, entry.ruleKind,
    entry.templateEnabled, Object.entries(entry.parameterDefaults).sort()]);
}

export function planImport(current, incoming) {
  const known = new Map(current.map(e => [e.id, e]));
  const contents = new Map(current.map(e => [definition(e), e]));
  const preview = { added: [], duplicates: [], conflicts: [] };
  for (const raw of incoming) {
    const entry = normalizeKnowledgeEntry(raw);
    const existing = known.get(entry.id);
    const signature = definition(entry);
    if (contents.has(signature)) preview.duplicates.push(entry);
    else if (existing) preview.conflicts.push({ entry, existing });
    else {
      preview.added.push(entry);
      known.set(entry.id, entry);
    }
    contents.set(signature, entry);
  }
  return preview;
}

export function mergeImport(current, preview, strategy) {
  const merged = new Map([...current, ...preview.added].map(e => [e.id, e]));
  for (const { entry } of preview.conflicts) {
    if (strategy === 'overwrite') merged.set(entry.id, entry);
    if (strategy === 'copy') {
      const copy = normalizeKnowledgeEntry({ ...entry, id: '' });
      merged.set(copy.id, copy);
    }
  }
  return [...merged.values()];
}

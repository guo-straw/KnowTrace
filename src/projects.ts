import { displayPath } from './paths';
import type { Project, Repository, Workspace } from './types';

export function projectName(project: Pick<Project, "root">) {
  return displayPath(project.root).replace(/[\\/]+$/, '').split(/[\\/]/).pop() || project.root;
}

export function memberIds(project: Project) {
  return [project.gitId, project.folderId].filter((id): id is string => !!id);
}

export function projectEntries(workspace: Workspace | null): Repository[] {
  if (!workspace) return [];
  const bound = new Set<string>();
  const entries = (workspace.projects ?? []).map(project => {
    const ids = memberIds(project);
    ids.forEach(id => bound.add(id));
    const repos = workspace.repositories.filter(repo => ids.includes(repo.id));
    return {
      id: project.id, name: projectName(project), root: project.root,
      remote: repos.find(repo => repo.remote)?.remote ?? '',
      memoryCount: repos.reduce((sum, repo) => sum + repo.memoryCount, 0),
    };
  });
  return [...entries, ...workspace.repositories.filter(repo => !bound.has(repo.id))];
}

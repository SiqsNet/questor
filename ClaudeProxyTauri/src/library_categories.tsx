import { BookOpen, Brain, FileText, FolderPlus, Plus } from 'lucide-react';
import type { KnowledgeDocument } from './types';
import { tr } from './i18n';

export type LibraryCategory = 'all' | 'skill' | 'reference' | 'local';
export function libraryCategory(document: KnowledgeDocument): Exclude<LibraryCategory, 'all'> {
  if (document.kind === 'skill') return 'skill';
  if (!document.builtin && (document.status === 'confirmed' || document.status === 'unconfirmed' || /^(zadanie|debata):\/\//.test(document.source_path))) return 'local';
  return 'reference';
}
export function categoryTitle(category: LibraryCategory): string {
  return category === 'local' ? tr('library.local_title') : category === 'skill' ? tr('features.skill') : category === 'reference' ? tr('features.referencje') : tr('library.all');
}

export function LibraryCategories({ documents, selected, select, disabled, importFiles }: {
  documents: KnowledgeDocument[]; selected: LibraryCategory; select: (category: LibraryCategory) => void;
  disabled: boolean; importFiles: (kind: 'skill' | 'reference', folder: boolean) => void;
}) {
  const categories = ['skill', 'reference', 'local'] as const;
  return <div className="knowledge-import" aria-label={tr('library.categories')}>
    {categories.map(category => {
      const Icon = category === 'skill' ? BookOpen : category === 'local' ? Brain : FileText;
      const count = documents.filter(document => libraryCategory(document) === category && !(document.kind === 'reference' && document.skill_dir)).length;
      return <div className={`knowledge-category${selected === category ? ' selected' : ''}`} key={category}>
        <button type="button" className="knowledge-category-select" aria-label={categoryTitle(category)} aria-pressed={selected === category} onClick={() => select(category)}>
          <Icon size={21}/><span><strong>{categoryTitle(category)} <span className="knowledge-category-count">{count}</span></strong>
            <span className="knowledge-category-description">{tr(category === 'skill' ? 'features.metodyka_i_instrukcje_pracy' : category === 'local' ? 'library.local_description' : 'features.dokumentacja_i_materialy_zrodlowe')}</span></span>
        </button>
        <div className="knowledge-category-actions">
          {category === 'local' ? <button type="button" className="button secondary small" onClick={() => select('local')}><Brain size={13}/>{tr('library.show_entries')}</button> : <>
            <button type="button" className="button secondary small" disabled={disabled} onClick={() => importFiles(category, false)}><Plus size={13}/>{tr(category === 'skill' ? 'features.plik' : 'features.pliki')}</button>
            <button type="button" className="button secondary small" disabled={disabled} onClick={() => importFiles(category, true)}><FolderPlus size={13}/>{tr(category === 'skill' ? 'features.folder_skilla' : 'features.folder')}</button>
          </>}
        </div>
      </div>;
    })}
  </div>;
}

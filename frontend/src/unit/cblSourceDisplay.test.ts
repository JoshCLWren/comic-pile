import { describe, expect, it } from 'vitest'
import {
  catalogSourceTitle,
  displayCblRepository,
  displayCblSourceName,
  displayCblSourcePath,
  displayCblSourceTitle,
  displayReadingListName,
  isFilesystemSourceLocation,
  ownedListTitle,
  readerDescription,
  sharedDefinitionTitle,
} from '../utils/cblSourceDisplay'

describe('cblSourceDisplay', () => {
  it('extracts a reader-friendly name without .cbl extension', () => {
    expect(displayCblSourceName('Marvel/Events/CBH/[Marvel] [2024-2026] The New Marvel Ultimate Universe 2.0 (CBH).cbl')).toBe(
      'The New Marvel Ultimate Universe 2.0 (CBH)',
    )
    expect(displayCblSourceName('Ultimate.cbl')).toBe('Ultimate')
    expect(displayCblSourceName('/tmp/lists/Ultimate.cbl')).toBe('Ultimate')
    expect(displayCblSourceName('Marvel/Events/CBH/Ultimate.cbl')).toBe('Ultimate')
  })

  it('returns null for empty strings', () => {
    expect(displayCblSourceName('')).toBeNull()
    expect(displayCblSourceName('   ')).toBeNull()
  })

  it('returns null when no name remains after stripping', () => {
    expect(displayCblSourceName('/')).toBeNull()
    expect(displayCblSourceName('dir/')).toBeNull()
    expect(displayCblSourceName('/mnt/bigdata/CBL-ReadingLists')).toBeNull()
    expect(displayCblSourceName('[Marvel].cbl')).toBeNull()
  })

  it('does not strip .cbl when not at the end', () => {
    expect(displayCblSourceName('file.cbl.backup')).toBe('file.cbl.backup')
  })

  it('works with Windows-style paths', () => {
    expect(displayCblSourceName('C:\\path\\to\\file.cbl')).toBe('file')
    expect(displayCblSourceName('C:\\path\\to\\Marvel\\Ultimate.cbl')).toBe('Ultimate')
  })

  it('keeps the supplied title and drops metadata tags and the .cbl extension', () => {
    expect(
      displayCblSourceTitle(
        '[Marvel] [2024-2026] The New Marvel Ultimate Universe 2.0 (CBH)',
        'Marvel/Events/CBH/[Marvel] [2024-2026] The New Marvel Ultimate Universe 2.0 (CBH).cbl',
      ),
    ).toBe('The New Marvel Ultimate Universe 2.0 (CBH)')
    expect(displayCblSourceTitle('Ultimate Universe', 'Ultimate.cbl')).toBe('Ultimate Universe')
    expect(displayCblSourceTitle('Ultimate Universe.cbl', 'Ultimate.cbl')).toBe('Ultimate Universe')
    expect(displayCblSourceTitle('  Ultimate Universe  ', 'Ultimate.cbl')).toBe('Ultimate Universe')
  })

  it('falls back to the source path when the supplied title is unusable', () => {
    expect(displayCblSourceTitle('', 'Marvel/Events/CBH/Ultimate.cbl')).toBe('Ultimate')
    expect(displayCblSourceTitle('   ', 'Marvel/Events/CBH/Ultimate.cbl')).toBe('Ultimate')
    expect(displayCblSourceTitle(null, 'Marvel/Events/CBH/Ultimate.cbl')).toBe('Ultimate')
    expect(displayCblSourceTitle(undefined, 'Marvel/Events/CBH/Ultimate.cbl')).toBe('Ultimate')
    // A title that is only metadata tags leaves nothing readable behind.
    expect(displayCblSourceTitle('[Marvel]', 'Marvel/Events/CBH/Ultimate.cbl')).toBe('Ultimate')
  })

  it('returns null when neither the title nor the path is readable', () => {
    expect(displayCblSourceTitle('', '')).toBeNull()
    expect(displayCblSourceTitle('[Marvel]', '/mnt/bigdata/CBL-ReadingLists')).toBeNull()
  })

  it('maps the production mirror path to the public repository', () => {
    expect(isFilesystemSourceLocation('/mnt/bigdata/CBL-ReadingLists')).toBe(true)
    expect(displayCblRepository('/mnt/bigdata/CBL-ReadingLists')).toBe(
      'JoshCLWren/CBL-ReadingLists',
    )
    expect(displayCblSourcePath('/mnt/bigdata/CBL-ReadingLists/Marvel/Ultimate.cbl')).toBe(
      'Marvel/Ultimate.cbl',
    )
  })

  it('keeps GitHub-style repositories and relative source paths', () => {
    expect(displayCblRepository('JoshCLWren/CBL-ReadingLists')).toBe(
      'JoshCLWren/CBL-ReadingLists',
    )
    expect(displayCblSourcePath('Marvel/Ultimate.cbl')).toBe('Marvel/Ultimate.cbl')
    expect(isFilesystemSourceLocation('Marvel/Ultimate.cbl')).toBe(false)
  })

  it('does not return a bare host directory as a source path', () => {
    expect(displayCblSourcePath('/mnt/bigdata/CBL-ReadingLists')).toBeNull()
  })

  it('recognizes file URLs, relative mnt paths, and nested /mnt/ locations', () => {
    expect(isFilesystemSourceLocation('file:/mnt/bigdata/CBL-ReadingLists')).toBe(true)
    expect(isFilesystemSourceLocation('mnt/bigdata/CBL-ReadingLists')).toBe(true)
    expect(isFilesystemSourceLocation('mirror/mnt/CBL-ReadingLists')).toBe(true)
    expect(displayCblRepository('')).toBeNull()
    expect(displayCblRepository('/var/lib/comicpile')).toBeNull()
    expect(displayCblRepository('/data/CBL-ReadingLists/')).toBe('JoshCLWren/CBL-ReadingLists')
  })

  it('falls back to a filename for other filesystem paths and ignores blanks', () => {
    expect(displayCblSourcePath('')).toBeNull()
    expect(displayCblSourcePath('/tmp/lists/Ultimate.cbl')).toBe('Ultimate')
    expect(displayCblSourcePath('/tmp/lists')).toBeNull()
    expect(displayCblSourcePath('/mnt/bigdata/CBL-ReadingLists/')).toBeNull()
    // The API strips the host directories, which leaves the bare mirror name.
    expect(displayCblSourcePath('CBL-ReadingLists')).toBeNull()
    expect(displayCblSourcePath('/tmp/lists/.cbl')).toBeNull()
  })
})



describe('CBL source identifier boundaries', () => {
  it('uses readable labels for internal Reading List references', () => {
    expect(displayCblSourceName('custom-cbl:1000002')).toBe('Custom Reading List')
    expect(displayCblSourcePath('custom-cbl:1000002')).toBeNull()
    expect(displayCblSourceTitle('custom-cbl:1000002', 'Marvel/Alpha Flight.cbl')).toBe('Alpha Flight')
    expect(displayCblSourceTitle('custom-cbl:1000002', 'custom-cbl:1000002')).toBe('Custom Reading List')
    expect(displayCblRepository('custom-cbl:1000002')).toBeNull()
  })

  it('never treats an absolute filesystem location as a declared source title', () => {
    expect(displayCblSourceTitle('/mnt/backup/Alpha Flight.cbl', 'Marvel/Alpha Flight.cbl')).toBe('Alpha Flight')
    expect(displayCblSourceTitle('C:/backup/Alpha Flight.cbl', 'Marvel/Alpha Flight.cbl')).toBe('Alpha Flight')
    expect(isFilesystemSourceLocation('C:/backup/Alpha Flight.cbl')).toBe(true)
    expect(displayCblRepository('C:/private/comics')).toBeNull()
  })
})

describe('owned Reading List names', () => {
  it('preserves reader-chosen names verbatim', () => {
    expect(displayReadingListName('[Favorites]', 'custom-cbl:1')).toBe('[Favorites]')
    expect(displayReadingListName('[DC] Crisis', 'custom-cbl:2')).toBe('[DC] Crisis')
    expect(displayReadingListName('  [Marvel] [2024-2026] My List  ', 'custom-cbl:3')).toBe(
      '[Marvel] [2024-2026] My List',
    )
    expect(displayReadingListName('Crisis.cbl', 'custom-cbl:4')).toBe('Crisis.cbl')
  })

  it('still hides stored references and host filesystem locations', () => {
    expect(displayReadingListName('custom-cbl:1000002', 'custom-cbl:1000002')).toBe(
      'Custom Reading List',
    )
    expect(displayReadingListName(undefined, 'custom-cbl:1000002')).toBe('Custom Reading List')
    expect(
      displayReadingListName('/mnt/bigdata/CBL-ReadingLists/Alpha Flight.cbl'),
    ).toBe('Alpha Flight')
    expect(displayReadingListName('', 'Marvel/Alpha Flight.cbl')).toBe('Alpha Flight')
  })
})

it('recognizes the catalog subtitle but preserves ambiguous punctuation, volumes and credits', () => {
  expect(displayCblSourceTitle('[DC] [2021-2022] Supergirl_ Woman of Tomorrow by Tom King', 'source.cbl'))
    .toBe('Supergirl: Woman of Tomorrow by Tom King')
  expect(displayCblSourceTitle('[DC] [Volume 2] Crisis_Order B by Doe', 'source.cbl'))
    .toBe('[Volume 2] Crisis_Order B by Doe')
})

describe('one catalog display rule for results, preview and Following (#7358)', () => {
  const raw = '[DC] [2021-2022] Supergirl_ Woman of Tomorrow by Tom King'

  it('returns a reader-facing title with recognized publisher and years as context', () => {
    expect(catalogSourceTitle(raw, `DC/Elseworlds/${raw}.cbl`)).toEqual({
      title: 'Supergirl: Woman of Tomorrow by Tom King',
      context: 'DC · 2021–2022',
    })
    expect(catalogSourceTitle(null, 'Marvel/Events/Ultimate.cbl')).toEqual({
      title: 'Ultimate',
      context: '',
    })
    // A tags-only name falls back to the file name without borrowing its tags.
    expect(catalogSourceTitle('[Marvel]', 'Marvel/Events/Ultimate.cbl')).toEqual({
      title: 'Ultimate',
      context: '',
    })
  })

  it('formats a shared definition only while its name matches its catalog source', () => {
    expect(sharedDefinitionTitle({ name: raw, source_path: `DC/Elseworlds/${raw}.cbl` })).toEqual({
      title: 'Supergirl: Woman of Tomorrow by Tom King',
      context: 'DC · 2021–2022',
    })
    // Renamed or personal names stay verbatim, including brackets and underscores.
    expect(sharedDefinitionTitle({ name: '[DC] My_List', source_path: 'DC/My_List.cbl' })).toEqual({
      title: '[DC] My_List',
      context: '',
    })
    expect(sharedDefinitionTitle({ name: raw, source_path: 'DC/Renamed.cbl' })).toEqual({
      title: raw,
      context: '',
    })
    expect(sharedDefinitionTitle({ name: raw, source_path: null })).toEqual({
      title: raw,
      context: '',
    })
    expect(sharedDefinitionTitle({ name: '[Volume 2] Crisis_Order B by Doe', source_path: '[Volume 2] Crisis_Order B by Doe.cbl' })).toEqual({
      title: '[Volume 2] Crisis_Order B by Doe',
      context: '',
    })
  })

  it('sanitizes path and custom-cbl names and gives no context to a tags-only title', () => {
    expect(ownedListTitle({ name: 'custom-cbl:42', catalog_name: 'custom-cbl:42' })).toEqual({
      title: 'Custom Reading List',
      context: '',
    })
    expect(ownedListTitle({ name: 'custom-cbl:42', catalog_name: null })).toEqual({
      title: 'Custom Reading List',
      context: '',
    })
    expect(
      ownedListTitle({
        name: '/mnt/bigdata/CBL-ReadingLists/Alpha Flight.cbl',
        catalog_name: '/mnt/bigdata/CBL-ReadingLists/Alpha Flight.cbl',
      }),
    ).toEqual({ title: 'Alpha Flight', context: '' })
    expect(
      ownedListTitle({
        name: '/mnt/bigdata/CBL-ReadingLists',
        catalog_name: '/mnt/bigdata/CBL-ReadingLists',
      }),
    ).toEqual({ title: 'Reading List', context: '' })
    expect(ownedListTitle({ name: '[DC]', catalog_name: '[DC]' })).toEqual({
      title: 'Reading List',
      context: '',
    })
    expect(ownedListTitle({ name: raw, catalog_name: raw })).toEqual({
      title: 'Supergirl: Woman of Tomorrow by Tom King',
      context: 'DC · 2021–2022',
    })

    expect(sharedDefinitionTitle({ name: 'custom-cbl:42', source_path: 'custom-cbl:42' })).toEqual({
      title: 'Custom Reading List',
      context: '',
    })
    expect(sharedDefinitionTitle({ name: 'custom-cbl:42', source_path: 'DC/Other.cbl' })).toEqual({
      title: 'Custom Reading List',
      context: '',
    })
    expect(
      sharedDefinitionTitle({
        name: '/mnt/bigdata/CBL-ReadingLists/Alpha Flight.cbl',
        source_path: '/mnt/bigdata/CBL-ReadingLists/Alpha Flight.cbl',
      }),
    ).toEqual({ title: 'Alpha Flight', context: '' })
    expect(sharedDefinitionTitle({ name: '[DC]', source_path: '[DC].cbl' })).toEqual({
      title: 'Shared Reading List',
      context: '',
    })
  })

  it('drops only the generated migration description and keeps real notes', () => {
    expect(readerDescription('Preserved from existing Reading Plan 20; owned issue references only.')).toBeNull()
    expect(readerDescription('Preserved from existing Reading Plan 20; owned issue references only…')).toBeNull()
    expect(readerDescription('My reading plan for winter')).toBe('My reading plan for winter')
    expect(readerDescription('  ')).toBeNull()
  })
})

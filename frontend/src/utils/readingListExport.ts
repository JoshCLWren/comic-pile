/**
 * Browser-side mechanics for exporting a Reading List as a `.cbl` file.
 *
 * The API returns the CBL XML; this module owns only the download: a stable
 * file name derived from the list's own name, an object URL, and the cleanup
 * that must run whether or not the click succeeded.
 */

/**
 * File stem for an exported list: the list name reduced to a safe slug.
 *
 * @param name - List name as the reader typed it.
 * @returns A lowercase dashed slug, or the fallback stem when nothing remains.
 */
export function readingListExportFileName(name: string): string {
  return name.replace(/[^a-z0-9]+/gi, '-').replace(/^-|-$/g, '') || 'custom-reading-list'
}

/**
 * Download one CBL XML payload as a file in the current tab.
 *
 * @param fileName - Download name, including the `.cbl` extension.
 * @param xml - CBL document text returned by the export endpoint.
 */
export function downloadReadingListExport(fileName: string, xml: string): void {
  const url = URL.createObjectURL(new Blob([xml], { type: 'application/xml' }))
  const anchor = document.createElement('a')
  try {
    anchor.href = url
    anchor.download = fileName
    document.body.appendChild(anchor)
    anchor.click()
  } finally {
    anchor.remove()
    URL.revokeObjectURL(url)
  }
}
import ImageWithLoading from '../../../components/ImageWithLoading'
import Modal from '../../../components/Modal'
import { useCoverRendition } from '../../../hooks/useCoverRendition'
import { coverUrlForDisplay } from '../../../utils/coverImageSource'

interface ComicCoverViewerProps {
  isOpen: boolean
  onClose: () => void
  /** Stored cover URL, whatever provider size it names. */
  imageUrl: string | null
  alt: string
}

/**
 * The full-screen cover viewer: the one surface that asks for the provider
 * original (#8407). If that rendition is missing it shows the stored URL.
 */
export function ComicCoverViewer({ isOpen, onClose, imageUrl, alt }: ComicCoverViewerProps) {
  const { url, markFailed } = useCoverRendition(coverUrlForDisplay(imageUrl, 'full'), imageUrl)
  return (
    <Modal
      isOpen={isOpen}
      title="Comic Cover"
      onClose={onClose}
      data-testid="cover-viewer-modal"
      size="large"
    >
      {url && <ImageWithLoading src={url} alt={alt} className="w-full rounded-lg" onError={markFailed} />}
    </Modal>
  )
}

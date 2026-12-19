import { useContext } from 'react'
import { AuthContext } from '../contexts/AuthContext'

export function useComicVineEditor(): boolean {
  const user = useContext(AuthContext)?.user
  return user?.is_admin === true && user.can_edit_comicvine === true
}

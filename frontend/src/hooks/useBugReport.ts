import { useCallback, useState } from 'react'
import { bugReportsApi } from '../services/api-bug-reports'
import { getApiErrorDetail } from '../utils/apiError'
import type { BugReportReceipt, ReportType } from '../components/BugReportModal'
import type { DiagnosticData } from './useDiagnostics'

interface BugReportPayload {
  report_type: ReportType
  title: string
  description: string
  diagnostics?: DiagnosticData
}

export function useBugReport() {
  const [isSubmitting, setIsSubmitting] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const submit = useCallback(async (
    reportType: ReportType,
    title: string,
    description: string,
    diagnosticData: DiagnosticData | null,
  ): Promise<BugReportReceipt> => {
    setIsSubmitting(true)
    setError(null)
    try {
      const reportPayload: BugReportPayload = { report_type: reportType, title, description }
      if (diagnosticData) {
        reportPayload.diagnostics = diagnosticData
      }
      const response = await bugReportsApi.create(reportPayload)
      return { id: response.id, name: response.name, issueUrl: response.issue_url }
    } catch (err: unknown) {
      setError(getApiErrorDetail(err) ?? 'Failed to submit report')
      throw err
    } finally {
      setIsSubmitting(false)
    }
  }, [])

  return { isSubmitting, error, submit }
}

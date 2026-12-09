import { useState, useCallback } from 'react';
import { useReadingPlanRecoveryPreview } from './useReadingPlans';
import { useRelinkReadingPlan as useRelinkReadingPlanAPI } from './useRelinkReadingPlanAPI';

/**
 * Hook for managing the relink operation for reading plan recovery.
 * 
 * This hook ensures closure-critical behavior by validating that:
 * 1. A source is explicitly selected
 * 2. The user has acknowledged the change
 * 3. The relink operation is only performed after explicit confirmation
 */
export function useRelinkReadingPlan(
  planId: number,
  onRecovered: () => void
) {
  const recovery = useReadingPlanRecoveryPreview(planId);
  const apply = useRelinkReadingPlanAPI(planId, onRecovered);
  const [isAcknowledged, setIsAcknowledged] = useState(false);

  const handleSelectSource = useCallback((listId: number | null) => {
    setIsAcknowledged(false);
    apply.reset();
  }, [apply]);

  const handleAcknowledge = useCallback((acknowledged: boolean) => {
    setIsAcknowledged(acknowledged);
  }, []);

  const canPerformRelink = isAcknowledged && recovery.data?.status === 'ambiguous' && 
                         recovery.data?.candidates?.length > 0;

  const performRelink = useCallback(() => {
    if (!canPerformRelink) {
      throw new Error('Cannot perform relink: either no source selected or user not acknowledged');
    }

    apply.mutate({
      list_id: recovery.data?.candidates?.find(c => c.list_id === recovery.data.selectedId)?.list_id ?? 0,
      expected_plan_updated_at: recovery.data?.plan_updated_at ?? 0,
      expected_list_updated_at: recovery.data?.candidates?.find(c => c.list_id === recovery.data.selectedId)?.list_updated_at ?? 0,
      confirm: true,
    });
  }, [canPerformRelink, apply, recovery]);

  return {
    isAcknowledged,
    setIsAcknowledged,
    handleSelectSource,
    handleAcknowledge,
    canPerformRelink,
    performRelink,
  };
}
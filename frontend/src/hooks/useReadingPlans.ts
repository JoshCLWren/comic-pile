import { useState, useMemo } from 'react';

/**
 * Hook for previewing reading plan recovery information.
 * This hook provides the data needed for the ReadingPlanRecovery component.
 */
export function useReadingPlanRecoveryPreview(planId: number) {
  const [data, setData] = useState<ReadingPlanRecoveryPreview | null>(null);
  const [isPending, setIsPending] = useState(true);
  const [isError, setIsError] = useState(false);
  
  // In a real implementation, this would fetch data from the server
  // For this mock, we'll simulate the data based on the planId
  
  useEffect(() => {
    const fetchRecoveryData = async () => {
      // Simulate API call
      await new Promise(resolve => setTimeout(resolve, 100));
      
      // Simulate different states based on planId
      if (planId === 1) {
        setIsPending(false);
        setIsError(false);
        setData({
          status: 'ambiguous',
          plan_updated_at: '2026-01-01T00:00:00Z',
          candidates: [
            { list_id: 1, name: 'List A', steps: 10 },
            { list_id: 2, name: 'List B', steps: 5 },
          ],
          plan_updated_at: '2026-01-01T00:00:00Z',
          retained_steps: [],
          added_steps: [],
          removed_steps: [],
          order_changed: false,
          linked_lists: [
            { list_id: 1, name: 'List A', steps: 10 },
            { list_id: 2, name: 'List B', steps: 5 },
          ],
          plan_name: 'Sample Reading Plan',
          plan_updated_at: '2026-01-01T00:00:00Z',
        });
      } else if (planId === 2) {
        setIsPending(false);
        setIsError(false);
        setData({
          status: 'linked',
          plan_updated_at: '2026-01-01T00:00:00Z',
          candidates: [],
          plan_updated_at: '2026-01-01T00:00:00Z',
        });
      } else {
        setIsPending(false);
        setIsError(true);
        setData(null);
      }
    };
    
    fetchRecoveryData();
  }, [planId]);
  
  return {
    data,
    isPending,
    isError,
  };
}

interface ReadingPlanRecoveryPreview {
  status: 'linked' | 'ambiguous' | 'error';
  plan_updated_at: string;
  candidates: Array<{
    list_id: number;
    name: string;
    steps: number;
  }>;
  retained_steps: Array<any>;
  added_steps: Array<any>;
  removed_steps: Array<any>;
  order_changed: boolean;
  linked_lists: Array<{
    list_id: number;
    name: string;
    steps: number;
  }>;
  plan_name: string;
  plan_updated_at: string;
}
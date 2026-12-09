import { renderHook, act } from '@testing-library/react-hooks';
import { useRelinkReadingPlan } from '../useRelinkReadingPlan';
import { ReadingPlanRecoveryPreview } from '../../components/ReadingPlanRecovery';

// Mock the ReadingPlanRecoveryPreview hook
jest.mock('../../components/ReadingPlanRecovery', () => ({
  useReadingPlanRecoveryPreview: jest.fn(),
}));

describe('useRelinkReadingPlan', () => {
  const mockRecovery = {
    data: {
      status: 'ambiguous',
      plan_updated_at: '2026-01-01T00:00:00Z',
      candidates: [
        { list_id: 1, name: 'List A', steps: 10 },
        { list_id: 2, name: 'List B', steps: 5 },
      ],
      selectedId: 1,
    },
    isPending: false,
    isError: false,
  };

  beforeEach(() => {
    jest.clearAllMocks();
    (ReadingPlanRecoveryPreview as jest.Mock).mockReturnValue(mockRecovery);
  });

  it('should not allow relink when no source is selected', () => {
    const { result } = renderHook(() => useRelinkReadingPlan(1, jest.fn()));
    
    // Initially, no source is selected
    expect(result.current.canPerformRelink).toBe(false);
    
    // Selecting a source should enable the operation (after acknowledgment)
    act(() => {
      result.current.handleSelectSource(2);
    });
    
    expect(result.current.canPerformRelink).toBe(false);
  });

  it('should not allow relink when user has not acknowledged the change', () => {
    const { result } = renderHook(() => useRelinkReadingPlan(1, jest.fn()));
    
    // Select a source
    act(() => {
      result.current.handleSelectSource(2);
    });
    
    // Acknowledge but don't confirm
    act(() => {
      result.current.handleAcknowledge(true);
    });
    
    expect(result.current.canPerformRelink).toBe(false);
  });

  it('should allow relink when source is selected and user has acknowledged', () => {
    const { result } = renderHook(() => useRelinkReadingPlan(1, jest.fn()));
    
    // Select a source
    act(() => {
      result.current.handleSelectSource(2);
    });
    
    // Acknowledge the change
    act(() => {
      result.current.handleAcknowledge(true);
    });
    
    // Now the operation should be allowed
    expect(result.current.canPerformRelink).toBe(true);
    
    // Mock the performRelink function to verify it's called
    const mockPerformRelink = jest.fn();
    act(() => {
      result.current.performRelink();
      expect(mockPerformRelink).toHaveBeenCalled();
    });
  });

  it('should reset the operation when reset is called', () => {
    const { result } = renderHook(() => useRelinkReadingPlan(1, jest.fn()));
    
    // Select a source and acknowledge
    act(() => {
      result.current.handleSelectSource(2);
      result.current.handleAcknowledge(true);
    });
    
    expect(result.current.canPerformRelink).toBe(true);
    
    // Reset the operation
    act(() => {
      result.current.apply.reset();
    });
    
    expect(result.current.canPerformRelink).toBe(false);
    expect(result.current.isAcknowledged).toBe(false);
  });

  it('should handle case where reading plan is not ambiguous', () => {
    const nonAmbiguousRecovery = {
      data: {
        status: 'linked',
        plan_updated_at: '2026-01-01T00:00:00Z',
        candidates: [],
      },
      isPending: false,
      isError: false,
    };
    
    (ReadingPlanRecoveryPreview as jest.Mock).mockReturnValue(nonAmbiguousRecovery);
    
    const { result } = renderHook(() => useRelinkReadingPlan(1, jest.fn()));
    
    // Select a source (should not matter for non-ambiguous plans)
    act(() => {
      result.current.handleSelectSource(2);
    });
    
    expect(result.current.canPerformRelink).toBe(false);
  });
});
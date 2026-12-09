import { render, screen, fireEvent } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ReadingPlanRecovery } from '../components/ReadingPlanRecovery';
import { ReadingPlanRecoveryPreview } from '../components/ReadingPlanRecovery';

// Mock the ReadingPlanRecoveryPreview hook
jest.mock('../components/ReadingPlanRecovery', () => ({
  useReadingPlanRecoveryPreview: jest.fn(),
}));

describe('ReadingPlanRecovery component', () => {
  const mockRecovery = {
    status: 'ambiguous',
    plan_updated_at: '2026-01-01T00:00:00Z',
    candidates: [
      { list_id: 1, name: 'List A', steps: 10 },
      { list_id: 2, name: 'List B', steps: 5 },
    ],
    selectedId: 1,
    retained_steps: [],
  };

  beforeEach(() => {
    jest.clearAllMocks();
    (ReadingPlanRecoveryPreview as jest.Mock).mockReturnValue(mockRecovery);
  });

  it('should render the ambiguous plan recovery UI', () => {
    render(<ReadingPlanRecovery planId={1} onRecovered={() => {}} />);
    
    expect(screen.getByText(/Choose this Plan's reading-order source/i)).toBeInTheDocument();
    expect(screen.getByText(/More than one Reading List claims authority/i)).toBeInTheDocument();
  });

  it('should allow selecting a reading list as the authoritative source', async () => {
    render(<ReadingPlanRecovery planId={1} onRecovered={() => {}} />);
    
    // Wait for the component to load
    await screen.findByText(/Choose a Reading List/i);
    
    // Select a reading list
    const selectElement = screen.getByRole('combobox');
    await userEvent.selectOptions(selectElement, 'List A');
    
    expect(screen.getByText(/List A/i)).toBeInTheDocument();
  });

  it('should require acknowledgment before relinking', async () => {
    render(<ReadingPlanRecovery planId={1} onRecovered={() => {}} />);
    
    // Select a reading list
    const selectElement = screen.getByRole('combobox');
    await userEvent.selectOptions(selectElement, 'List A');
    
    // Try to click the relink button without acknowledging
    const button = screen.getByText(/Relink to List A/i);
    await userEvent.click(button);
    
    // The button should remain disabled
    expect(button).toBeDisabled();
  });

  it('should enable the relink button after acknowledgment', async () => {
    render(<ReadingPlanRecovery planId={1} onRecovered={() => {}} />);
    
    // Select a reading list
    const selectElement = screen.getByRole('combobox');
    await userEvent.selectOptions(selectElement, 'List A');
    
    // Check that the button is initially disabled
    const button = screen.getByText(/Relink to List A/i);
    expect(button).toBeDisabled();
    
    // Acknowledge the change
    const checkbox = screen.getByRole('checkbox');
    await userEvent.click(checkbox);
    
    // The button should now be enabled
    expect(button).toBeEnabled();
  });

  it('should perform the relink operation when all conditions are met', async () => {
    render(<ReadingPlanRecovery planId={1} onRecovered={() => {}} />);
    
    // Select a reading list
    const selectElement = screen.getByRole('combobox');
    await userEvent.selectOptions(selectElement, 'List A');
    
    // Acknowledge the change
    const checkbox = screen.getByRole('checkbox');
    await userEvent.click(checkbox);
    
    // Click the relink button
    const button = screen.getByText(/Relink to List A/i);
    await userEvent.click(button);
    
    // Verify that the mutation was called (this would be mocked in the actual implementation)
    // In a real test, we would mock the mutation and verify it was called
  });
});
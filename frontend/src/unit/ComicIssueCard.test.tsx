it('clears an existing alias with a blank draft', async () => {
     render(
       <ComicIssueCard issueId={75} card={{ ...card, issue_number: '3', issue_number_alias: '100' }} threadTitle="Saga" issueNumber="3" status="read" />,
       { wrapper },
     )
     await userEvent.click(screen.getByRole('button', { name: 'Edit alias' }))
     await userEvent.clear(screen.getByLabelText(/Story-arc or overall number/))
     await userEvent.click(screen.getByRole('button', { name: 'Save alias' }))
     await waitFor(() => expect(patch).toHaveBeenCalledExactlyOnceWith(75, expect.objectContaining({
       issueNumberAlias: null, issueNumberAliasProvided: true,
     })))
   })

   it('hides alias when it is blank or duplicates the authored number', () => {
     render(
       <ComicIssueIdentity
         threadTitle="Saga"
         issueNumber="3"
         issueNumberAlias=" 3 "
         status="unread"
         rating={null}
       />,
     )
     expect(screen.queryByTestId('comic-issue-alias-number')).not.toBeInTheDocument()
     rerender(
       <ComicIssueIdentity
         threadTitle="Saga"
         issueNumber="3"
         issueNumberAlias="   "
         status="unread"
         rating={null}
       />,
     )
     expect(screen.queryByTestId('comic-issue-alias-number')).not.toBeInTheDocument()
   })
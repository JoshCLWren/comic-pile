test('legacy helper', async ({page}) => {
  await page.request.get('/api/v1/threads/stale')
})

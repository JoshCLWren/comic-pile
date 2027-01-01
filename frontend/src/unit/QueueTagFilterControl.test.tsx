it('allows unselecting a tag via chip X button when at the limit', async () => {
    const many = Array.from({ length: MAX_QUEUE_TAG_FILTERS + 1 }, (_, index) =>
      tag(index + 1, `Tag ${index + 1}`),
    )
    listTags.mockResolvedValue({ tags: many })
    const selected = Array.from({ length: MAX_QUEUE_TAG_FILTERS }, (_, index) => index + 1)
    const onToggleTag = vi.fn()
    render(
      <QueueTagFilterControl
        tagIds={selected}
        tagLimitMessage={QUEUE_TAG_LIMIT_MESSAGE}
        onToggleTag={onToggleTag}
        onClearTags={vi.fn()}
      />,
    )
    const panel = await openPanel()
    await within(panel).findAllByTestId('queue-tag-filter-option')

    // Find the selected chips
    const chips = await within(panel).findAllByTestId('queue-tag-filter-selected')
    expect(chips).toHaveLength(MAX_QUEUE_TAG_FILTERS)

    // Click the X button on the first selected chip to unselect it
    fireEvent.click(within(chips[0]).getByRole('button', { name: /Remove .* tag filter/ }))

    // Verify the tag was unselected
    expect(onToggleTag).toHaveBeenCalledWith(1)

    // Verify the limit message is still shown (since we still have 19 tags selected)
    expect(within(panel).getByTestId('queue-tag-filter-limit')).toHaveTextContent(
      QUEUE_TAG_LIMIT_MESSAGE,
    )
  })

  it('never reads or writes Roll\u2019s saved tag filters', async () => {
    const { onToggleTag } = renderControl([1])
    const panel = await openPanel()
    const options = await within(panel).findAllByTestId('queue-tag-filter-option')
    fireEvent.click(options[0])
    fireEvent.click(within(panel).getByTestId('queue-tag-filter-clear'))
    expect(onToggleTag).toHaveBeenCalled()

    expect(getRollFilters).not.toHaveBeenCalled()
    expect(saveRollFilters).not.toHaveBeenCalled()
  })

})
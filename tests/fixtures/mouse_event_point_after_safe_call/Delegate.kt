private interface BridgeIndicatorBase : ProgressIndicatorEx{
  var reporter:  RawProgressReporter
}

private class BridgeIndicator(val coroutineContext: CoroutineContext, private val isModalFlag: Boolean) : BridgeIndicatorBase by BridgeIndicatorEx(coroutineContext) {

  override fun getModalityState(): ModalityState = coroutineContext.contextModality() ?: ModalityState.nonModal()

  override fun isModal(): Boolean {
    return isModalFlag
  }
}

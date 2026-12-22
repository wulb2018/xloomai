// case: 002-preview-err
// stage: types
// expect: error X0491 @ 9
// expect: error X0491 @ 11

/// Preview 在结果或参数任何一层都报 X0491。
pub interface HasPreview @1 remote {
    /// 结果带 Preview。
    fn ret_p() -> Preview[I64]
    /// 参数里嵌套 Preview。
    fn arg_p(xs: List[Option[Preview[String]]]) -> Unit
}

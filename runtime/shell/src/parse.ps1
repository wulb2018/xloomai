# 用 PowerShell 自己的解析器看一条命令，只看不运行。
# 每条记录以 U+001E 结尾，字段用 U+001F 隔开，第一个字段是种类：
#   E 行号 说明        写法不对
#   C 名字 参数…       运行一个命令
#   M 对象 方法 参数…  调用 .NET 的方法
#   W 文件             输出重定向到文件
# 名字和参数的第一个字符：= 是知道的文字，- 是参数名，{ 是脚本块，? 是运行时才知道的。
$ns = 'Management.Automation.Language.'
$found = New-Object Text.StringBuilder
function Is($a, $type) { $a -is [type]("$ns$type") }
function Emit($fields) { [void]$found.Append(($fields -join [char]31) + [char]30) }
function Inner($statements) {
    foreach ($s in $statements) {
        if ((Is $s PipelineAst) -and $s.PipelineElements.Count -eq 1 -and (Is $s.PipelineElements[0] CommandExpressionAst)) {
            Show $s.PipelineElements[0].Expression
        } else { '?' + $s.Extent.Text }
    }
}
function Show($a) {
    if (Is $a CommandParameterAst) { '-' + $a.ParameterName; if ($a.Argument) { Show $a.Argument } }
    elseif (Is $a ArrayLiteralAst) { foreach ($e in $a.Elements) { Show $e } }
    elseif (Is $a ParenExpressionAst) { Inner $a.Pipeline }
    elseif ((Is $a ArrayExpressionAst) -or (Is $a SubExpressionAst)) { Inner $a.SubExpression.Statements }
    elseif (Is $a ScriptBlockExpressionAst) { '{' }
    elseif ((Is $a VariableExpressionAst) -and $known[$a.VariablePath.UserPath]) { $known[$a.VariablePath.UserPath] }
    elseif ((Is $a ConstantExpressionAst) -or (Is $a ExpandableStringExpressionAst)) { '=' + $a.Value }
    elseif ((Is $a BinaryExpressionAst) -and $a.Operator -eq 'Plus') {
        $l = @(Show $a.Left); $r = @(Show $a.Right)
        if ($l.Count -eq 1 -and $r.Count -eq 1 -and $l[0][0] -eq '=' -and $r[0][0] -eq '=') { $l[0] + $r[0].Substring(1) }
        else { '?' + $a.Extent.Text }
    }
    else { '?' + $a.Extent.Text }
}

$known = @{}; $tokens = $errors = $null
$tree = [Management.Automation.Language.Parser]::ParseInput($env:X_COMMAND, [ref]$tokens, [ref]$errors)
if ($errors) { Emit 'E', $errors[0].Extent.StartLineNumber, $errors[0].Message }
# 只赋过一次值、值是写明的文字的变量，当成那段文字。
foreach ($a in $tree.FindAll({ Is $args[0] AssignmentStatementAst }, $true)) {
    if (-not (Is $a.Left VariableExpressionAst)) { continue }
    $name = $a.Left.VariablePath.UserPath
    $value = @(if ((Is $a.Right CommandExpressionAst) -and $a.Operator -eq 'Equals' -and -not $known.ContainsKey($name)) { Show $a.Right.Expression })
    $known[$name] = if ($value.Count -eq 1 -and $value[0][0] -eq '=') { $value[0] } else { '' }
}
foreach ($a in $tree.FindAll({ $true }, $true)) {
    if (Is $a CommandAst) { Emit (@('C') + @($a.CommandElements | ForEach-Object { Show $_ })) }
    elseif (Is $a InvokeMemberExpressionAst) {
        Emit (@('M', $a.Expression.Extent.Text, $a.Member.Extent.Text) + @($a.Arguments | Where-Object { $_ } | ForEach-Object { Show $_ }))
    }
    elseif (Is $a FileRedirectionAst) { Emit (@('W') + @(Show $a.Location)) }
}
[Console]::OutputEncoding = New-Object Text.UTF8Encoding $false
[Console]::Out.Write($found.ToString())

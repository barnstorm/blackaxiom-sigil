param([Parameter(Mandatory)][string]$Blender,[Parameter(Mandatory)][string]$Godot,[Parameter(Mandatory)][string]$Sigil)
$ErrorActionPreference = 'Stop'
$Sigil=(Resolve-Path $Sigil).Path
$dir=New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ("sigil-"+[guid]::NewGuid()))
$catalog="$dir/catalog.json"
foreach ($phase in 'initial','reimport'){
  $extra=@()
  if ($phase -eq 'reimport') { $extra=@('--revise') }
  & $Blender -b --factory-startup --python-exit-code 1 --python "$PSScriptRoot/bench.py" -- $dir.FullName @extra
  if($LASTEXITCODE){throw 'Blender export failed'}
  if ($phase -eq 'initial'){
    Copy-Item "$dir/source.json" $catalog
    $model="$dir/bench.glb"
  } else {
    $model="$dir/renamed.glb"
    $preview=& $Sigil preview $catalog "$dir/source.json" coast:assets --complete | ConvertFrom-Json
    if($preview.batch.edits.Count -ne 1 -or $preview.batch.edits[0].op -ne 'detach'){throw 'unexpected change'}
    & $Sigil import $catalog "$dir/source.json" coast:assets --complete $preview.digest
    if($LASTEXITCODE){throw 'import failed'}
  }
  $before=(Get-FileHash $model).Hash
  $log=& $Godot --headless --path "$PSScriptRoot" --script check.gd -- $Sigil $catalog $model $phase
  $log
  if($LASTEXITCODE -or $log -notcontains 'SIGIL_ART_OK' -or (Get-FileHash $model).Hash -ne $before){throw 'Godot integration failed'}
}
Write-Output "Verified editable assets and catalog in $dir"

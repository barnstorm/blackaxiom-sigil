param([string]$Output=(Join-Path ([IO.Path]::GetTempPath()) ("sigil-candidate-"+[guid]::NewGuid())))
$ErrorActionPreference='Stop'
$root=(Resolve-Path "$PSScriptRoot/../..").Path
if(Test-Path -LiteralPath $Output){throw 'Use a fresh output directory'}
$bundle=New-Item -ItemType Directory -Path $Output
$build=Join-Path $bundle.FullName 'build'
$dest=New-Item -ItemType Directory -Path "$bundle/package"
foreach($repo in 'blackaxiom-nexus','blackaxiom-sigil'){
    $src=Join-Path $root $repo
    $copy=New-Item -ItemType Directory -Path "$dest/$repo"
    foreach($file in 'Cargo.toml','Cargo.lock','LICENSE','src','include','README.md','SPECIFICATION.md','ARCHITECTURE.md','tests','benches','examples','schemas','fixtures','verify'){
        if(Test-Path -LiteralPath "$src/$file"){Copy-Item -LiteralPath "$src/$file" -Destination $copy -Recurse}
    }
}
$bin=New-Item -ItemType Directory -Path "$dest/bin"
Push-Location "$dest/blackaxiom-sigil"
try{
    cargo build --release --locked --jobs 2 --target-dir $build
    if($LASTEXITCODE){throw 'Clean build failed'}
    foreach($file in 'sigil.exe','sigil.dll','sigil.dll.lib'){Copy-Item "$build/release/$file" $bin}
    $sigil="$bin/sigil.exe"
    $scratch="$bundle/scene.json"
    Copy-Item fixtures/coast.json $scratch
    function Invoke-Catalog {
        $json=& $sigil @args
        if($LASTEXITCODE){throw "Failed $args"}
        $json | ConvertFrom-Json -NoEnumerate
    }
    if((Invoke-Catalog find $scratch mark coast:net_repair).Count -ne 6){throw 'editor count'}
    Invoke-Catalog attach $scratch port placement p1 mark coast:oak coast:local
    if((Invoke-Catalog labels $scratch port placement p1).Count -ne 3){throw 'attach'}
    Invoke-Catalog detach $scratch port placement p1 mark coast:oak coast:local
    if((Invoke-Catalog labels $scratch port placement p1).Count -ne 2){throw 'detach'}
    Invoke-Catalog export $scratch "$bundle/public.json"
    if((Invoke-Catalog find "$bundle/public.json" mark coast:net_repair).Count -ne 5){throw 'public count'}
    Invoke-Catalog pack $scratch "$dest/sample"
    Invoke-Catalog verify-pack "$dest/sample"
    python verify/reader.py "$dest/sample"
    if($LASTEXITCODE){throw 'Independent reader failed'}
    clang -D_CRT_SECURE_NO_WARNINGS -Iinclude tests/smoke.c "$bin/sigil.dll.lib" -o "$bin/smoke.exe"
    if($LASTEXITCODE){throw 'C client failed to compile'}
    $native=& "$bin/smoke.exe" fixtures/coast.json | ConvertFrom-Json -NoEnumerate
    if($LASTEXITCODE -or $native.Count -ne 2){throw 'C ABI failed'}
    $rust=@((Invoke-Catalog find "$bundle/public.json" mark coast:net_repair),(Invoke-Catalog labels "$bundle/public.json" port placement p1))
    if((ConvertTo-Json $native -Depth 8 -Compress) -ne (ConvertTo-Json $rust -Depth 8 -Compress)){throw 'C and Rust disagree'}
}finally{Pop-Location}
Get-ChildItem -LiteralPath $dest -Filter '*.sigil-lock' -Recurse -File | Remove-Item
Push-Location $dest
try{
    $files=Get-ChildItem -File -Recurse | Sort-Object FullName
    $files | ForEach-Object { "$((Get-FileHash -LiteralPath $_.FullName).Hash)  $([IO.Path]::GetRelativePath($dest.FullName,$_.FullName))" } | Set-Content SHA256SUMS
    Compress-Archive -Path ./* -DestinationPath "$bundle/sigil-win64.zip"
    Get-FileHash "$bundle/sigil-win64.zip" | Format-List
}finally{Pop-Location}
$install=Join-Path $bundle.FullName 'extracted'
Expand-Archive -LiteralPath "$bundle/sigil-win64.zip" -DestinationPath $install
foreach ($line in Get-Content -LiteralPath "$install/SHA256SUMS"){
    $expected,$relative=$line -split '  ',2
    if((Get-FileHash -LiteralPath (Join-Path $install $relative)).Hash -ne $expected){throw "checksum mismatch $relative"}
}
& "$install/bin/sigil.exe" verify-pack "$install/sample"
if($LASTEXITCODE){throw 'Installed pack invalid'}
& "$install/bin/smoke.exe" "$install/blackaxiom-sigil/fixtures/coast.json"
if($LASTEXITCODE){throw 'Installed native reader failed'}
Write-Output "CANDIDATE_OK $bundle"

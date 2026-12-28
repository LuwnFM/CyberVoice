import test from 'node:test';
import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {execFileSync, spawnSync} from 'node:child_process';
import {copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, dirname, basename} from 'node:path';
import {pathToFileURL} from 'node:url';

const cmd=readFileSync('setup.cmd','utf8');
test('the installer and shipped files do not require PowerShell scripts',()=>{
  assert.doesNotMatch(cmd,/powershell|pwsh|\.ps1|executionpolicy|unblock-file/i);
  assert.doesNotMatch(readFileSync('.github/workflows/windows.yml','utf8'),/setup\.ps1/i);
  assert.equal(cmd.match(/\b[a-f0-9]{64}\b/g)?.length,13);
  assert.doesNotMatch(cmd,/tar\.exe|llama\.zip|llama-server/i);
  assert.match(cmd,/--unpack-model/);
  assert.match(cmd,/--proto "=https" --proto-redir "=https"/);
});

test('Windows setup handles source, portable, upgrade, offline reuse and corrupt files',
  {skip:process.platform!=='win32'||!existsSync('cybervoice.exe')},t=>{
    const temp=mkdtempSync(join(tmpdir(),'cv-test-'));
    t.after(()=>rmSync(temp,{recursive:true,force:true}));
    const root=join(temp,'Игра & голос (1)!');
    const dist=join(temp,'dist');
    const data=join(temp,'data');
    for (const dir of [root,dist,data]) mkdirSync(dir);
    const script=join(root,'setup.cmd');
    const run=(args,expected=0)=>{
      const result=spawnSync(process.env.ComSpec,['/d','/c','setup.cmd','-NoPause',...args],{
        cwd:root,timeout:30000,encoding:'utf8',windowsHide:true
      });
      assert.equal(result.status,expected,[args,result.error,result.stdout,result.stderr].join('\n'));
      assert.ok(!readdirSync(root).some(n=>n.startsWith('.setup-')));
      return result.stdout;
    };
    writeFileSync(script,cmd);
    assert.match(run([],2),/CyberVoice-windows-x64/);
    run(['-TextOnly'],2);
    run(['-bad-option'],2);
    run(['-Help']);
    assert.ok(!existsSync(join(root,'models')));

    const asr='sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8';
    const tts='kokoro-int8-en-v0_19';
    // CI creates fixtures with Python so a missing Windows bzip2 cannot mask installer regressions.
    const bundle=(name,files)=>{
      const src=join(data,name);
      for(const path of files) {
        const file=join(src,path);
        mkdirSync(dirname(file),{recursive:true});
        writeFileSync(file,'fixture');
      }
      const out=join(dist,name+'.tar.bz2');
      execFileSync('python',['-c',
        'import sys,tarfile; f=tarfile.open(sys.argv[1],"w:bz2"); f.add(sys.argv[2],arcname=sys.argv[3]); f.close()',
        out,src,name]);
    };
    bundle(tts,['tokens.txt','voices.bin','espeak-ng-data/phondata','model.int8.onnx']);
    bundle(asr,['tokens.txt','bpe.vocab','encoder.int8.onnx','encoder.int8.weights','decoder.int8.onnx','joiner.int8.onnx']);
    writeFileSync(join(dist,'translation.gguf'),'model');
    const voices=[...cmd.matchAll(/^call :phononFile "[^"]+" "([^"]+)" /gm)];
    assert.equal(voices.length,10);
    for(const [,file] of voices) {
      const path=join(dist,basename(file));
      mkdirSync(dirname(path),{recursive:true});
      writeFileSync(path,'phonon fixture');
    }
    // Substitute only the test copy's download source and expected hashes.
    // The production installer accepts no URL, path or hash overrides.
    const dest=pathToFileURL(dist).href.replaceAll('%','%%');
    const local=cmd.replace('--proto "=https" --proto-redir "=https"','--proto "=file"')
      .replace('"%stage%\\%~2" "%~1"','"%stage%\\%~2" "'+dest+'/%~2"')
      .replace(/^.*\b[a-f0-9]{64}\b.*$/gm,line=>{
        const file=line.includes('call :phononFile')?basename(line.split('"')[3]):
          line.includes('tts-models')?tts+'.tar.bz2':line.includes('asr-models')?asr+'.tar.bz2':
          'translation.gguf';
        return line.replace(/\b[a-f0-9]{64}\b/,createHash('sha256').update(readFileSync(join(dist,file))).digest('hex'));
      });
    assert.ok(local.includes('file:///'));
    writeFileSync(script,local);
    copyFileSync('cybervoice.exe',join(root,'cybervoice.exe'));
    run(['-Dev','-TextOnly','-NoPhonon']);
    const pack=join(root,'models','phonon-31m-en');
    assert.ok(!existsSync(pack));
    assert.match(run(['-VoicesOnly']),/Phonon voices ready/);
    run(['-TextOnly']);
    for(const [,file] of voices) assert.ok(existsSync(join(pack,file)));
    assert.ok(existsSync(join(root,'models',tts,'voices.bin')));
    assert.ok(!existsSync(join(root,'models',asr)));

    const archive=join(dist,asr+'.tar.bz2');
    const valid=readFileSync(archive);
    writeFileSync(archive,'bad archive');
    assert.match(run([],1),/SHA-256 mismatch/);
    assert.ok(!existsSync(join(root,'models',asr)));
    writeFileSync(archive,valid);
    run([]);
    assert.ok(existsSync(join(root,'models',asr,'bpe.vocab')));
    rmSync(dist,{recursive:true});
    run([]);
    run(['-textonly']);
    const phonon=join(pack,'model.q8.gguf');
    writeFileSync(phonon,'corrupt');
    assert.match(run(['-TextOnly'],1),/SHA-256 mismatch/);
    run(['-TextOnly','-NoPhonon']);
    writeFileSync(phonon,'phonon fixture');
    rmSync(join(root,'models',asr,'tokens.txt'));
    assert.match(run([],1),/Missing .*tokens.txt/);
    run(['-TextOnly']);
    writeFileSync(join(root,'models','translation.gguf'),'corrupt');
    assert.match(run(['-TextOnly'],1),/SHA-256 mismatch/);
  });

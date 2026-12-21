#include "sigil.h"
#include <stdio.h>
#include <assert.h>
#include <string.h>
int main(int argc,char **argv){
 assert(argc==2 && sigil_abi_version()==1);
 FILE *f=fopen(argv[1],"rb"); assert(f);
 uint8_t buf[16384];size_t n=fread(buf,1,sizeof buf,f);fclose(f);
 const char *q="[{\"op\":\"find\",\"symbol\":{\"kind\":\"mark\",\"id\":\"coast:net_repair\"}},{\"op\":\"labels\",\"reference\":{\"instance_id\":\"port\",\"namespace\":\"placement\",\"local_id\":\"p1\"}}]";
 for(int i=0;i<100;i++){
 sigil_catalog *c=NULL;sigil_buffer b;
 assert(sigil_open(NULL,1,&c)&&!c);
 assert(!sigil_open(buf,n,&c)&&c);
 assert(sigil_query(c,buf,SIZE_MAX,&b)&&!b.data&&!b.len);
 assert(!sigil_query(c,(const uint8_t*)q,strlen(q),&b));
 assert(b.len);
 if(!i)fwrite(b.data,1,b.len,stdout);
 sigil_free(b);sigil_close(c);
 }
 return 0;
}

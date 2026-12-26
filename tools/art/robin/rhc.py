"""Read and write frames of the character packs (engine/src/hdcharacters.rs)."""
import struct,zlib,sys
from pathlib import Path
import numpy as np
HD=Path.home()/'.local/share/robinhood-rs/hd/Characters'
def read(i,root=HD):
    b=(root/f'{i//128:05}.rhc').read_bytes();crc,x,o,l=struct.unpack_from('<4I',b,8+16*(i%128))
    return np.frombuffer(zlib.decompress(b[o:o+l]),'<u2'),crc
def rgba(p,w,h):
    p=p.reshape(h,w).astype(int);o=np.zeros((h,w,4),np.uint8);r,g,b=p>>11,p>>5&63,p&31
    o[...,0],o[...,1],o[...,2],o[...,3]=r<<3|r>>2,g<<2|g>>4,b<<3|b>>2,255
    o[(p==0x7c0)|(p==0x7e0)]=0;o[p==0x1f]=(0,0,0,110);return o
